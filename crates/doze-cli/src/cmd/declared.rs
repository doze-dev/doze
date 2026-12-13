//! The stack as doze.hcl declares it, for when no daemon runs it: the instances in the config's order, each asleep,
//! with the address it will be reached at and what Open will open (Go `statusData` and `endpointValue` with no live
//! view). Both are made by the daemon's own rules ([`doze_daemon::address::declared`]), so a stopped stack and a
//! running one say the same; the rows draw the way the daemon's do, so `status` has one renderer whether the daemon is
//! up or not.

use doze_config::{Config, Instance, Kind};
use doze_control::InstanceView;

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
    InstanceView {
        name: i.name.clone(),
        kind: i.kind().as_str().to_owned(),
        engine: i.ty.clone(),
        version: i.version.clone(),
        state: String::new(),
        endpoint: d.endpoint,
        domain: d.domain,
        address: d.address,
        open_url: d.open_url,
        needs: i.deps.iter().map(|d| d.name.clone()).collect(),
        declared: true,
        paused: !i.enabled,
        // A container's image, where the daemon puts it too (what the engine column shows).
        run: i.container().map_or_else(String::new, |c| c.image.clone()),
        ..InstanceView::default()
    }
}
