//! The stack as doze.hcl declares it, for when no daemon runs it: the instances in the config's order, each asleep,
//! with the address it will be reached at and what Open will open (Go `statusData` and `endpointValue` with no live
//! view). Both are made by the daemon's own rules ([`doze_daemon::address::declared`]), so a stopped stack and a
//! running one say the same; the rows draw the way the daemon's do, so `status` has one renderer whether the daemon is
//! up or not.

use doze_config::{Config, Instance, Kind, Spec};
use doze_control::InstanceView;
use doze_order::Keyed;

/// Every declared instance, asleep, with the machine's names registry as it is now (who holds the front door).
pub(crate) fn views(cfg: &Config) -> Vec<InstanceView> {
    let names = doze_os::home::doze_home()
        .map(|h| doze_names::peek(&h))
        .unwrap_or_default();
    cfg.instances.iter().map(|i| view(cfg, i, &names)).collect()
}

/// The module blocks that set no `port`: they listen on their module's default, which only the module knows, and the
/// CLI reads doze.hcl without modules. Go's full load shows that port; this says it is the module's rather than
/// print nothing (which would read as "no port").
pub(crate) fn module_ports(cfg: &Config) -> Vec<String> {
    cfg.instances
        .iter()
        .filter(|i| i.kind() == Kind::Module && i.port == 0 && i.listen.is_empty())
        .map(|i| i.name.clone())
        .collect()
}

/// The names doze.hcl declares, in its order.
pub(crate) fn names(cfg: &Config) -> Vec<String> {
    cfg.instances.iter().map(|i| i.name.clone()).collect()
}

fn view(cfg: &Config, i: &Instance, names: &doze_names::Peek) -> InstanceView {
    let d = doze_daemon::address::declared(cfg, i, names);
    let common = i.shared().filter(|_| cfg.defaults.names);
    let common = common.map(|s| s.address(true)).unwrap_or_default();
    let shared_address = if common == d.address {
        String::new()
    } else {
        common
    };
    InstanceView {
        name: i.name.clone(),
        kind: i.kind().as_str().to_owned(),
        engine: i.ty.clone(),
        version: i.version.clone(),
        state: String::new(),
        ports: d.ports,
        endpoint: d.endpoint,
        domain: d.domain,
        address: d.address,
        open_url: d.open_url,
        url: d.url,
        url_shown: d.url_shown,
        needs: i.deps.iter().map(|d| d.name.clone()).collect(),
        declared: true,
        paused: !i.enabled,
        shared: i.shared().map(|s| s.name.clone()).unwrap_or_default(),
        shared_address,
        // A container's image, where the daemon puts it too (what the engine column shows).
        run: match &i.spec {
            Spec::Container(_) | Spec::Shared(_) => i.run_shown(),
            Spec::Command(_) | Spec::Module(_) | Spec::None => String::new(),
        },
        ..InstanceView::default()
    }
}

/// What doze.hcl writes of an instance, for the app (`status --json`, daemon up or down): its run line, its port, its
/// domains (a secret in the run line as the file writes it), what it needs (the file's order), the file's own words where it refers to each (the Grid's tooltips), and
/// the 127.0.0.1 ports it fixes (doze-config's one rule; the checks before Up look only at them). The loader is their
/// one reader: the app reads no doze.hcl itself.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub(crate) struct Written {
    #[serde(skip_serializing_if = "String::is_empty")]
    run: String,
    #[serde(skip_serializing_if = "is_zero")]
    port: u16,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    domains: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    needs: Vec<String>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    refs: doze_config::quotes::Quotes,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fixed: Vec<Fixed>,
}

/// One 127.0.0.1 port a block fixes, and what in the block fixes it (`host_port = 8025`).
#[derive(Debug, Clone, Default, serde::Serialize)]
pub(crate) struct Fixed {
    port: u16,
    why: String,
}

fn is_zero(p: &u16) -> bool {
    *p == 0
}

/// Each declared instance's [`Written`], by name.
pub(crate) fn written(cfg: &Config) -> std::collections::BTreeMap<String, Written> {
    cfg.instances
        .iter()
        .map(|i| {
            let run = match &i.spec {
                doze_config::Spec::Command(_) => i.run_shown(),
                _ => String::new(),
            };
            let w = Written {
                run,
                port: i.port,
                domains: i.domains.clone(),
                needs: i.deps.iter().map(|d| d.name.clone()).collect(),
                refs: i.quotes.clone(),
                fixed: doze_config::ports::fixed(i, cfg.defaults.names)
                    .into_iter()
                    .map(|f| Fixed {
                        port: f.port,
                        why: f.why,
                    })
                    .collect(),
            };
            (i.name.clone(), w)
        })
        .keyed()
}
