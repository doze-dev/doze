//! What a container's references read: the stack as it is reached from inside the containers engine's VM. On this
//! machine an instance is at `127.0.0.1` (names off) or at its `.doze` name; inside the VM `127.0.0.1` is the
//! container itself, so every loopback host in what a container reads becomes [`HOST_FROM_VM`], the engine's name
//! for this machine. A `.doze` name is left as it is: the VM resolves it as this machine does.

use doze_hcl::Value;
use doze_hcl::eval::Context;
use doze_order::Keyed;
use std::collections::BTreeMap;

/// The engine's name for this machine, inside its VM (Docker's).
pub const HOST_FROM_VM: &str = "host.docker.internal";

/// The variables that hold the stack's addresses.
const ADDRESSED: [&str; 4] = ["module", "app", "service", "container"];

/// `ctx`'s addresses as a container sees them, to lay over it as a child scope.
pub(crate) fn seen_from_vm(ctx: &Context<'_>) -> BTreeMap<String, Value> {
    ADDRESSED
        .iter()
        .filter_map(|k| ctx.get(k).map(|v| ((*k).to_owned(), rewrite(v))))
        .keyed()
}

fn rewrite(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(from_vm(s)),
        Value::Object(m) => Value::Object(each(m)),
        Value::Map(t, m) => Value::Map(t.clone(), each(m)),
        Value::List(t, es) => Value::List(t.clone(), es.iter().map(rewrite).collect()),
        Value::Tuple(es) => Value::Tuple(es.iter().map(rewrite).collect()),
        // A set's order is its values': left as it is (no address is kept in one).
        other => other.clone(),
    }
}

fn each(m: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    m.iter().map(|(k, v)| (k.clone(), rewrite(v))).keyed()
}

/// One text with each loopback host (`127.0.0.1`, `[::1]`, `localhost` as a host) in place of [`HOST_FROM_VM`].
pub fn from_vm(s: &str) -> String {
    if s == "localhost" {
        return HOST_FROM_VM.to_owned();
    }
    let mut out = s
        .replace("127.0.0.1", HOST_FROM_VM)
        .replace("[::1]", HOST_FROM_VM);
    for (from, to) in [
        ("//localhost", "//host.docker.internal"),
        ("@localhost", "@host.docker.internal"),
        ("localhost:", "host.docker.internal:"),
    ] {
        out = out.replace(from, to);
    }
    out
}

/// Where the engine runs, for what a container on it can reach of this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineHost {
    /// macOS: the engine's VM carries TCP to `host.docker.internal` on to this machine's loopback (doze-containers
    /// decision 0022, in every engine since 0.1.1) and a `.doze` name to its address (decision 0024).
    Mac,
    /// Linux: `host.docker.internal` is the bridge's gateway, as under Docker Engine; a server on this machine's
    /// 127.0.0.1 is not reached, and a `.doze` name is a 127.0.x.y address, which in a container is its own.
    Linux,
    /// No engine (Windows): a stack's containers do not run, so there is nothing to say.
    None,
}

impl EngineHost {
    /// This machine's.
    pub fn here() -> EngineHost {
        if cfg!(target_os = "macos") {
            EngineHost::Mac
        } else if cfg!(target_os = "linux") {
            EngineHost::Linux
        } else {
            EngineHost::None
        }
    }
}

/// A container that reads another instance's address it cannot reach from where the engine runs: on this machine.
pub fn warnings(cfg: &crate::Config) -> Vec<String> {
    warnings_on(cfg, EngineHost::here())
}

/// [`warnings`] for an engine on `host`.
///
/// On a Mac only `handed_back`'s warning is said. The warning said that with names off a container could not reach
/// `127.0.0.1` (the reference read `host.docker.internal:<port>`, and the engine took that to its VM's router); a real
/// run refused it on 2026-12-08. Decision 0022 (engine 0.1.1, 9 Dec; the pinned engine is 0.1.4) carries that TCP on
/// to this machine's loopback when nothing answers on the router's address, which is where doze's front door listens
/// with names off. It does not carry UDP, which no reference names yet (docs/port/names/reachability.md, rows 2.2, 2.15).
///
/// On Linux the engine runs containers directly, and neither address reaches this machine: loopback with names off,
/// a 127.0.x.y name with names on (reachability.md, rows 9.3, 9.4). So it is said whatever the names.
pub fn warnings_on(cfg: &crate::Config, host: EngineHost) -> Vec<String> {
    if host == EngineHost::Mac {
        return handed_back(cfg);
    }
    if host != EngineHost::Linux {
        return Vec::new();
    }
    cfg.instances
        .iter()
        .filter(|i| i.enabled && i.kind() == crate::Kind::Container)
        .filter_map(|i| {
            let r = i.refs.iter().find(|r| r.name != i.name)?;
            Some(format!(
                "{} reads {}'s address, but on Linux a container cannot reach the rest of the project yet, so its connections there will fail. An app or a service can: run what is in {} as one",
                i.title(),
                cfg.instance(&r.name).map_or_else(|| r.to_string(), crate::Instance::title),
                i.name
            ))
        })
        .collect()
}

/// A container that reads, with names off, an instance that hands its address back to clients (a Kafka-compatible
/// broker's advertised listener; module protocol minor 5): the container reaches it at `host.docker.internal` but is
/// then told `127.0.0.1`, which inside the container is the container. With names on it is told the `.doze` name,
/// which the engine carries (doze-containers decision 0024). docs/port/names/reachability.md, row 2.6.
fn handed_back(cfg: &crate::Config) -> Vec<String> {
    if cfg.defaults.names {
        return Vec::new();
    }
    let how = match cfg.defaults.unnamed {
        Some(crate::model::Unnamed::NotSetUp) => "set them up here (doze dns-setup)",
        Some(crate::model::Unnamed::SwitchedOff) => "unset DOZE_ZONE",
        None => "take `names = false` out of the defaults block",
    };
    cfg.instances
        .iter()
        .filter(|i| i.enabled && i.kind() == crate::Kind::Container)
        .filter_map(|i| {
            let target = i
                .refs
                .iter()
                .filter(|r| r.name != i.name)
                .find_map(|r| cfg.instance(&r.name).filter(|t| t.hands_back))?;
            Some(format!(
                "{} reads {}'s address, which it hands back to its clients as 127.0.0.1 without .doze names, and inside a container that is the container: {how}, so it is handed the name",
                i.title(),
                target.title(),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::from_vm;

    #[test]
    fn loopback_hosts_become_the_engines_name_for_this_machine() {
        for (here, there) in [
            ("127.0.0.1", "host.docker.internal"),
            ("localhost", "host.docker.internal"),
            ("http://127.0.0.1:8080", "http://host.docker.internal:8080"),
            (
                "postgres://u:p@localhost:5432/db",
                "postgres://u:p@host.docker.internal:5432/db",
            ),
            ("redis://[::1]:6379", "redis://host.docker.internal:6379"),
            ("http://api.shop.doze:8080", "http://api.shop.doze:8080"),
            ("localhostess", "localhostess"),
        ] {
            assert_eq!(from_vm(here), there, "{here}");
        }
    }
}
