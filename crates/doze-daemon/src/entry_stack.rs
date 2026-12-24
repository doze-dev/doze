//! The engine's stack from a loaded config: each module instance planned through the catalog, each container block
//! through the containers engine.

use super::Modules;
use crate::catalog::Catalog;
use crate::planners::Grant;
use doze_config::Instance;
use doze_engine::stack::Planner;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The engine's stack, each module instance planned through the catalog (which asks its module: a blocking thread's)
/// with what the zone granted it, and each shared container asked for through `joins`.
pub(super) fn stack(
    cfg: &doze_config::Config,
    catalog: &Arc<Catalog>,
    grants: &BTreeMap<String, Grant>,
    joins: &crate::share::Joins,
) -> (
    doze_engine::stack::Stack,
    Modules,
    Vec<Arc<crate::container::ContainerPlanner>>,
    Option<crate::share::Parts>,
) {
    catalog.set_stack(&cfg.stack());
    let target = doze_fetch::triple();
    let modules = std::sync::Mutex::new(Modules::new());
    let program = std::env::current_exe().unwrap_or_else(|_| "doze".into());
    let containers: Vec<_> = cfg
        .instances
        .iter()
        .filter_map(|i| crate::container::ContainerPlanner::new(cfg, i, program.clone()))
        .map(Arc::new)
        .collect();
    let parts = crate::share::parts_of(cfg, &containers);
    let planner = |i: &Instance| -> Arc<dyn Planner> {
        if let Some(c) = containers.iter().find(|c| c.want().block == i.name) {
            return match &parts {
                Some(parts) => Arc::new(crate::share::SharedPlanner::new(c.clone(), parts.clone())),
                None => c.clone(),
            };
        }
        let (p, mi) = crate::planners::module(catalog, i, &target, grants.get(&i.name));
        if let Some(mi) = mi {
            crate::lock(&modules).insert(i.name.clone(), mi);
        }
        p
    };
    let wiring = doze_config::stack::Wiring {
        planner: &planner,
        outside: &|i| joins.part(i),
        extra_env: extra_env(cfg),
        fetch: catalog.service_downloads(),
    };
    let stack = doze_config::stack::to_stack(cfg, &wiring);
    let modules = modules
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    (stack, modules, containers, parts)
}

/// What every process the stack starts gets on top of the daemon's environment: the doze authority's variables, and,
/// when the daemon was started without a person's `PATH` (by the app at login), the login shell's `PATH` and tool
/// variables (`doze_os::shell_env`). A block's own `env` wins over both (`doze_engine::process::with_extra`).
fn extra_env(cfg: &doze_config::Config) -> BTreeMap<String, String> {
    static SAID: std::sync::Once = std::sync::Once::new();
    let found = doze_os::shell_env::once();
    SAID.call_once(|| {
        if !matches!(found, doze_os::shell_env::Found::Inherited) {
            crate::say::say(format_args!("PATH {}", found.said()));
        }
    });
    let mut env = found.vars().clone();
    env.extend(crate::ca_env::ca_env(cfg));
    env
}
