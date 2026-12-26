//! Checks across the whole stack once it is read: ports that collide, names that collide, and an
//! app's own domains (Go's `validate.go`, `network.go` and `domains.go`).
//!
//! A known gap: Go also refuses a module listener whose route name (from the module's declared
//! listeners, through `netplan`) is another block's doze name. Route names need the module's
//! listener declarations, which come through [`Modules`] once the module catalog declares them.

use crate::attrs::{instance_addr, join_host_port, split_host_port};
use crate::error::{At, Error, Result};
use crate::host::Host;
use crate::kinds::Head;
use crate::model::{Config, Instance, Kind, ModuleBody, Spec};
use crate::modules::{Call, Endpoint, Modules};
use doze_hcl::value::quote::go_quote;
use doze_order::Keyed;
use std::collections::BTreeMap;
use std::path::Path;

/// Every mistake in one refusal, which is drawn at the first one's place.
fn join(errs: Vec<(String, Option<At>)>) -> Result<()> {
    let Some((_, at)) = errs.first() else {
        return Ok(());
    };
    let at = at.clone();
    let all: Vec<String> = errs.into_iter().map(|(e, _)| e).collect();
    Err(Error::msg(all.join("\n")).about(at))
}

/// Go's `validatePorts`: every enabled instance needs an address, and no two share one.
pub fn ports(cfg: &Config, modules: &dyn Modules) -> Result<()> {
    let mut addrs: BTreeMap<String, String> = BTreeMap::new();
    let mut errs = Vec::new();
    for d in cfg.instances.iter().filter(|d| d.enabled) {
        let addr = match instance_addr(d, modules) {
            Ok(a) => a,
            Err(e) => {
                errs.push((e, cfg.place(&d.name)));
                continue;
            }
        };
        if addr.is_empty() || cfg.defaults.names {
            continue;
        }
        let mut uses = BTreeMap::from([(addr, go_quote(&d.name))]);
        // Without names but for this machine, the blocks were kept off them (`spread`); of two modules' the second moves
        // as it starts.
        if cfg.defaults.unnamed.is_none() {
            uses.extend(extra_listeners(d, modules));
            uses.extend(d.ports.iter().filter(|_| d.container().is_some()).map(|p| {
                let at = join_host_port("127.0.0.1", &p.port.to_string());
                (at, format!("{} of {}", p.title(), go_quote(&d.name)))
            }));
        }
        for (a, what) in uses {
            if let Some(other) = addrs.get(&a) {
                let said = format!(
                    "port conflict: {other} and {what} both use {a} — {}",
                    port_of_its_own(cfg)
                );
                errs.push((said, cfg.place(&d.name)));
                continue;
            }
            addrs.insert(a, what);
        }
    }
    join(errs)
}

/// What to do about two blocks at one address.
fn port_of_its_own(cfg: &Config) -> &'static str {
    match cfg.defaults.wants_names() {
        true => "give each instance a unique port",
        false => {
            "give each instance a unique port, or take `names = false` out of the defaults block, so that each has a name and an address of its own"
        }
    }
}

/// Go's `extraListenerAddrs`: a module's other listeners, which hold ports too.
pub(crate) fn extra_listeners(d: &Instance, modules: &dyn Modules) -> BTreeMap<String, String> {
    if d.ty == crate::model::COMMAND_ENGINE {
        return BTreeMap::new();
    }
    let host = loopback_host(d);
    with_call(d, &host, |call| modules.listeners(call, d.port))
        .into_iter()
        .map(|l| {
            (
                join_host_port(&host, &l.port.to_string()),
                format!("{} (its {} listener)", go_quote(&d.name), l.name),
            )
        })
        .keyed()
}

/// Whether module instance `d` hands its address back to clients, which dial it again themselves (module protocol
/// minor 5, `Listener::hands_back`: a Kafka-compatible broker's advertised listener).
pub(crate) fn hands_back(d: &Instance, modules: &dyn Modules) -> bool {
    d.kind() == crate::model::Kind::Module
        && with_call(d, &loopback_host(d), |call| modules.hands_back(call))
}

fn loopback_host(d: &Instance) -> String {
    split_host_port(&d.listen)
        .map(|(h, _)| h)
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "127.0.0.1".into())
}

/// `f` with the module call for instance `d`, its endpoint on `host`.
fn with_call<T>(d: &Instance, host: &str, f: impl FnOnce(&Call<'_>) -> T) -> T {
    let empty = ModuleBody::default();
    let body = match &d.spec {
        Spec::Module(b) => b,
        _ => &empty,
    };
    let ep = Endpoint::Tcp(join_host_port(host, &d.port.to_string()));
    let call = Call {
        ty: &d.ty,
        name: &d.name,
        version: &d.version,
        endpoint: &ep,
        body,
        dir: &d.dir,
    };
    f(&call)
}

/// The stack whose names the containers engine gives (`web.containers.doze`), and their index (`containers.doze`).
const ENGINES: &str = "containers";

/// The stack is not called what gives doze's own names: its services would sit among the containers that projects share,
/// names on or off, or, with names on, among the containers engine's.
pub fn stack_name(cfg: &Config) -> Result<()> {
    use doze_projects::shared::{NAME, is_config};
    let stack = cfg.stack();
    let (name, has) = match stack.as_str() {
        NAME if !is_config(Path::new(&cfg.home), Path::new(&cfg.path)) => (
            NAME,
            "the containers that projects share have their addresses",
        ),
        ENGINES if cfg.defaults.wants_names() => {
            (ENGINES, "the containers that you run have their names")
        }
        _ => return Ok(()),
    };
    let whose = match cfg.stack_name.is_empty() {
        true => ", as this one is after its folder",
        false => "",
    };
    Err(Error::msg(format!(
        "a stack cannot be called {name:?}{whose}: {has} under that \
         name (<name>.{name}.doze). Set another stack = \"…\" in this project's doze.hcl"
    ))
    .about(cfg.places.stack.clone()))
}

/// Go's `validateNetworks`, without route names (see the module docs): what a module's network
/// asks for is checked by [`ports`]; nothing else is decided here yet.
pub fn networks(_cfg: &Config, _modules: &dyn Modules) -> Result<()> {
    Ok(())
}

/// The domains that are not served on this machine, as names are switched off here. (Where names are not set up, that is
/// said of the whole stack, with the command.)
pub(crate) fn unserved(cfg: &Config) -> Vec<String> {
    if cfg.defaults.unnamed != Some(crate::model::Unnamed::SwitchedOff) {
        return Vec::new();
    }
    let with = cfg
        .instances
        .iter()
        .filter(|i| i.enabled && !i.domains.is_empty());
    with.map(|i| {
        format!(
            "{}: {} is not served here: names are switched off (DOZE_ZONE); it is at its port",
            i.title(),
            i.domains.join(", ")
        )
    })
    .collect()
}

/// Go's `validateAppDomains`: a domain is one app's, and domains need names. That they are not set up on this machine, or
/// switched off on it, is no mistake of the file: the app runs, at its port.
pub fn app_domains(cfg: &Config) -> Result<()> {
    let mut owner: BTreeMap<&str, &str> = BTreeMap::new();
    for d in &cfg.instances {
        for dom in &d.domains {
            if let Some(other) = owner.get(dom.as_str()) {
                return Err(Error::msg(format!(
                    "domain conflict: {} and {} both declare {dom}",
                    go_quote(other),
                    go_quote(&d.name)
                ))
                .with_fix(format!(
                    "keep {dom} on one app in doze.hcl, then: doze lint"
                ))
                .about(cfg.place(&d.name)));
            }
            owner.insert(dom, &d.name);
        }
        if !d.domains.is_empty() && !cfg.defaults.wants_names() {
            return Err(Error::msg(format!(
                "{} declares domains, which need names: take `names = false` out of the defaults block",
                go_quote(&d.name)
            ))
            .with_fix("take `names = false` out of the defaults block in doze.hcl, then: doze lint")
            .about(cfg.place(&d.name)));
        }
    }
    Ok(())
}

/// Go's `validateDomains`: with names, no two blocks may get the same one.
pub fn domains(cfg: &Config) -> Result<()> {
    if !cfg.defaults.wants_names() {
        return Ok(());
    }
    let mut owner: BTreeMap<String, &str> = BTreeMap::new();
    // A shared container has a name of its own, outside the stack.
    let named = |d: &&Instance| d.enabled && d.shared().is_none();
    for d in cfg.instances.iter().filter(named) {
        let dom = cfg.domain_for(&d.name);
        if let Some(other) = owner.get(&dom) {
            return Err(Error::msg(format!(
                "domain conflict: {} and {} both publish {dom} — rename one so the sanitized hostnames differ",
                go_quote(other),
                go_quote(&d.name)
            ))
            .with_fix("rename one of them in doze.hcl, then: doze lint")
            .about(cfg.place(&d.name)));
        }
        owner.insert(dom, &d.name);
    }
    Ok(())
}

/// An app's `domains`, `cert` and `key` as written, and the folder they are relative to.
#[derive(Debug, Clone, Copy)]
pub struct DomainDecl<'d> {
    pub domains: &'d [String],
    pub cert: &'d str,
    pub key: &'d str,
    pub base_dir: &'d str,
}

/// Go's `checkDomains`: the domains, lower case; the cert and key made absolute and checked.
pub fn check_domains(
    host: &dyn Host,
    head: &Head,
    what: &str,
    d: DomainDecl<'_>,
    shape: bool,
) -> std::result::Result<(Vec<String>, String, String), String> {
    if d.domains.is_empty() && d.cert.is_empty() && d.key.is_empty() {
        return Ok((Vec::new(), String::new(), String::new()));
    }
    if head.kind != Kind::App {
        return Err(format!(
            "{what}: `domains` is for app blocks; a {} is reached by its doze name",
            head.kind.as_str()
        ));
    }
    if d.domains.is_empty() {
        return Err(format!("{what}: `cert` and `key` go with `domains`"));
    }
    let mut out: Vec<String> = Vec::new();
    for dom in d.domains {
        host.valid_domain(dom)
            .map_err(|e| format!("{what}: domains: {e}"))?;
        let dom = crate::paths::go_lower(dom);
        let dom = dom.strip_suffix('.').unwrap_or(&dom).to_owned();
        if !registrable(&host.route_domain(&dom)) {
            return Err(format!(
                "{what}: domains: {} is a public suffix, not a domain of yours; declare a name under it",
                go_quote(&dom)
            ));
        }
        if out.contains(&dom) {
            return Err(format!(
                "{what}: domains: {} is listed twice",
                go_quote(&dom)
            ));
        }
        out.push(dom);
    }
    if d.cert.is_empty() != d.key.is_empty() {
        return Err(format!(
            "{what}: set both `cert` and `key`, or neither (doze then mints a certificate)"
        ));
    }
    let abs = |p: &str| {
        if p.is_empty() || Path::new(p).is_absolute() {
            p.to_owned()
        } else {
            crate::files::path_string(&crate::paths::clean(&Path::new(d.base_dir).join(p)))
        }
    };
    let (cert, key) = (abs(d.cert), abs(d.key));
    if !cert.is_empty() && !shape {
        for f in [&cert, &key] {
            if !host.abs(Path::new(f)).is_file() {
                return Err(format!("{what}: {f} is not a file"));
            }
        }
        for dom in &out {
            host.check_certificate(Path::new(&cert), Path::new(&key), dom)
                .map_err(|e| format!("{what}: {e}"))?;
        }
    }
    Ok((out, cert, key))
}

/// Go's `publicsuffix.EffectiveTLDPlusOne` succeeds: the name has a label of its own under its
/// public suffix.
fn registrable(name: &str) -> bool {
    crate::psl::effective_tld_plus_one(name).is_some()
}
