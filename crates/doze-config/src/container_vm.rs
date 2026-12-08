//! What a container's references read: the stack as it is reached from inside the containers engine's VM. On this
//! machine an instance is at `127.0.0.1` (names off) or at its `.doze` name; inside the VM `127.0.0.1` is the
//! container itself, so every loopback host in what a container reads becomes [`HOST_FROM_VM`], the engine's name
//! for this machine. A `.doze` name is left as it is: the VM resolves it as this machine does.

use doze_hcl::Value;
use doze_hcl::eval::Context;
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
        .collect()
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
    m.iter().map(|(k, v)| (k.clone(), rewrite(v))).collect()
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

/// A container that reads another instance's address while names are off: the address is this machine's loopback,
/// which the engine does not carry a container to yet (doze-containers; Docker Desktop does), so the reference only
/// works by name.
pub fn warnings(cfg: &crate::Config) -> Vec<String> {
    if cfg.defaults.names {
        return Vec::new();
    }
    cfg.instances
        .iter()
        .filter(|i| i.enabled && i.kind() == crate::Kind::Container)
        .filter_map(|i| {
            let r = i.refs.iter().find(|r| r.name != i.name)?;
            Some(format!(
                "{} reads {}'s address, which a container cannot reach on this machine while names are off: turn them on (defaults {{ names = true }}) so it reaches {} by name",
                i.title(),
                cfg.instance(&r.name).map_or_else(|| r.to_string(), crate::Instance::title),
                r.name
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
