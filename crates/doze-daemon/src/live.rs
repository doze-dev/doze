//! An instance put into a running daemon and taken out of it: how the daemon of the shared containers (`crate::share`)
//! has each one it is asked for. It gets the engine's service, its labels and its front, as a block of a doze.hcl does.
//! A refused start undoes it. Taken out, it leaves its data: only a reset deletes that. A stack's own daemon has what its
//! doze.hcl says, from its start to its end.

use crate::catalog::Catalog;
use crate::front::Front;
use crate::{Daemon, entry};
use doze_config::Instance;
use doze_control::{Response, fault};
use doze_engine::stack::{Planner, Service};
use doze_order::{Distinct, Order};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

/// What a daemon needs to add an instance, or to read its file again: the catalog that loaded its stack, where doze.hcl
/// is, and its front.
#[derive(Debug)]
pub struct Live {
    catalog: Arc<Catalog>,
    config: String,
    version: String,
    env: BTreeMap<String, String>,
    front: Arc<Front>,
}

impl Live {
    /// `env` is read before this process's environment, as [`entry::assemble`]'s.
    pub fn new(
        catalog: Arc<Catalog>,
        config: &Path,
        version: &str,
        env: BTreeMap<String, String>,
        front: Arc<Front>,
    ) -> Live {
        Live {
            catalog,
            config: config.to_string_lossy().into_owned(),
            version: version.into(),
            env,
            front,
        }
    }

    /// The names registry read once, names on: what Open opens for a name the front door serves.
    pub(crate) fn names(&self) -> Option<doze_names::Peek> {
        self.front.zone().peek()
    }

    /// Each change to the names registry ([`crate::names::Zone::changes`]).
    pub(crate) fn names_changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        self.front.zone().changes()
    }
}

/// An instance made ready to add.
struct Prepared {
    inst: Instance,
    service: Service,
    labels: crate::Labels,
    /// Where doze listens for it, if it fronts it.
    fronted: Option<crate::front::Fronted>,
    /// What the zone planned for it, before it was bound.
    grant: Option<crate::planners::Grant>,
}

fn failed(error: String, code: &str) -> Response {
    Response {
        ok: false,
        error,
        code: code.into(),
        ..Response::default()
    }
}

/// Builds what the engine and the views need of `inst`, planned by `by` (on a blocking thread: the zone reads files).
fn prepare(
    live: &Live,
    inst: Instance,
    by: Arc<dyn Planner>,
    declared: &[String],
    run_dir: &Path,
) -> Result<Prepared, String> {
    let cat = &live.catalog;
    if declared.contains(&inst.name) {
        return Err(format!("an instance named {:?} already exists", inst.name));
    }
    let fronted = entry::fronted_one(&inst, cat, false, run_dir);
    let zone = live.front.zone();
    let grant = match &fronted {
        Some(f) => {
            let plan = zone.plan(std::slice::from_ref(f))?;
            Some(zone.grant(&plan, f, run_dir))
        }
        None => None,
    };
    let planner = |_: &Instance| by.clone();
    let wiring = doze_config::stack::Wiring {
        planner: &planner,
        outside: &|_| None,
        extra_env: BTreeMap::new(),
        fetch: cat.service_downloads(),
    };
    let names: BTreeSet<&str> = declared.iter().map(String::as_str).distinct();
    let service = doze_config::stack::service(&inst, &wiring, &names);
    Ok(Prepared {
        labels: entry::label(&inst, cat, grant.as_ref()),
        inst,
        service,
        fronted,
        grant,
    })
}

/// What the front says of an instance it has just opened: where it listens, and the console link at the port its listener got
/// (not the planned one when that was taken).
pub(crate) fn opened_labels(
    l: &mut crate::Labels,
    inst: &Instance,
    grant: Option<&crate::planners::Grant>,
    live: &Live,
) {
    let name = &inst.name;
    if let Some(ep) = live.front.endpoint(name).filter(|e| !e.is_empty()) {
        l.bind = ep.clone();
        l.endpoint = ep;
    }
    if let Some(g) = grant
        && let Some((url, front)) = entry::console_of(
            inst,
            &live.catalog,
            Some(&entry::at_ports(g, &live.front.ports(name))),
        )
    {
        (l.web_url, l.console_front) = (url, front);
    }
    crate::ports_beside::opened(l, &live.front, name);
    l.name_held = live.front.zone().held(name).unwrap_or_default();
}

/// How an instance that is no block's is added.
pub(crate) struct RunAs {
    pub planner: Arc<dyn Planner>,
    /// Off from its first moment: nothing wakes it.
    pub off: bool,
    /// Its ports on 127.0.0.1 beside its name, by listener: those it has.
    pub localhost: BTreeMap<String, u16>,
}

/// Adds `inst`, which `run_as` plans, to the running stack.
///
/// # Errors
/// Why it was not added; nothing of it is left.
pub(crate) async fn add_planned(d: &Daemon, inst: Instance, run_as: RunAs) -> Result<(), String> {
    let live = d.inner.live.as_ref();
    let live = live.ok_or("this daemon cannot add instances")?;
    let e = d.engine();
    let stack = e.stack();
    // The engine's instances and the config's disabled ones (a name doze.hcl uses is taken either way).
    let mut declared: Vec<String> = stack.services.iter().map(|s| s.name.clone()).collect();
    declared.extend(d.labels().into_keys());
    declared.order();
    declared.dedup();
    let run_dir = stack.run_dir();
    let RunAs {
        planner,
        off,
        localhost,
    } = run_as;
    let owned = d.clone();
    let p = d
        .heavy(move || {
            let live = owned.inner.live.as_ref().ok_or_else(String::new)?;
            let mut p = prepare(live, inst, planner, &declared, &run_dir)?;
            crate::own_url::from_inside(&mut p.labels, &p.inst, &owned.engine().stack().name);
            if let Some(f) = p.fronted.as_mut() {
                f.localhost.extend(localhost);
            }
            Ok::<_, String>(p)
        })
        .await??;
    let name = p.inst.name.clone();
    let _held = d.claim(&name, "added")?;
    e.add_declared(p.service, doze_config::stack::node(&p.inst))
        .map_err(|e| e.to_string())?;
    crate::write(&d.inner.labels).insert(name.clone(), p.labels.clone());
    if let Err(err) = settle(d, &p.inst, off).await {
        undo(d, &name).await;
        return Err(err);
    }
    if let Some(f) = &p.fronted {
        if let Err(err) = live.front.add(f, &stack.run_dir()).await {
            undo(d, &name).await;
            return Err(err);
        }
        if let Some(l) = crate::write(&d.inner.labels).get_mut(&name) {
            opened_labels(l, &p.inst, p.grant.as_ref(), live);
        }
    }
    Ok(())
}

/// Runs `inst` in the place of the one of its name, which is stopped; its front stays open, with the port it has. Between
/// the two `meanwhile` is waited for.
///
/// # Errors
/// Why it was not: before the old one was stopped, and then nothing changed; or after, and then neither is there.
pub(crate) async fn replace_planned(
    d: &Daemon,
    inst: Instance,
    run_as: RunAs,
    meanwhile: impl Future<Output = ()>,
) -> Result<(), String> {
    let e = d.engine();
    let (name, run_dir, off) = (inst.name.clone(), e.stack().run_dir(), run_as.off);
    let mut declared: Vec<String> = d.labels().into_keys().collect();
    declared.retain(|n| *n != name);
    let owned = d.clone();
    let p = d
        .heavy(move || {
            let live = owned.inner.live.as_ref();
            let live = live.ok_or_else(|| "this daemon cannot add instances".to_owned())?;
            let mut p = prepare(live, inst, run_as.planner, &declared, &run_dir)?;
            crate::own_url::from_inside(&mut p.labels, &p.inst, &owned.engine().stack().name);
            opened_labels(&mut p.labels, &p.inst, p.grant.as_ref(), live);
            Ok::<_, String>(p)
        })
        .await??;
    let held = d.claim(&name, "changed")?;
    if !off {
        held.keeps_off();
    }
    e.remove(&name).await.map_err(|e| e.to_string())?;
    meanwhile.await;
    if let Err(err) = e.add_declared(p.service, doze_config::stack::node(&p.inst)) {
        forget(d, &name);
        return Err(err.to_string());
    }
    crate::write(&d.inner.labels).insert(name.clone(), p.labels.clone());
    if let Err(err) = settle(d, &p.inst, off).await {
        undo(d, &name).await;
        return Err(err);
    }
    Ok(())
}

/// One that is not to run is out of the run: it is shown, and nothing wakes it.
async fn settle(d: &Daemon, inst: &Instance, off: bool) -> Result<(), String> {
    if !inst.enabled || off {
        d.engine()
            .set_off(&inst.name, true)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Takes back an add that could not finish; a remove the engine refuses is said in the daemon's log.
async fn undo(d: &Daemon, name: &str) {
    if let Err(err) = d.engine().remove(name).await {
        crate::say::say(format_args!("taking back the add of {name:?}: {err}"));
    }
    forget(d, name);
}

fn forget(d: &Daemon, name: &str) {
    if let Some(live) = d.inner.live.as_ref() {
        live.front.remove(name);
    }
    crate::write(&d.inner.labels).remove(name);
}

/// Stops `name`, closes its front and forgets it.
pub(crate) async fn remove(d: &Daemon, name: &str) -> Response {
    if name.is_empty() {
        return failed("remove needs an instance name".into(), "");
    }
    let e = d.engine();
    if e.get(name).is_none() {
        return failed(format!("no instance named {name:?}"), fault::NOT_FOUND);
    }
    let held = match d.claim(name, "removed") {
        Ok(c) => c,
        Err(err) => return failed(err, ""),
    };
    if e.get(name).is_some_and(|i| !i.off) {
        held.keeps_off();
    }
    if let Err(err) = e.remove(name).await {
        return failed(err.to_string(), "");
    }
    forget(d, name);
    Response {
        ok: true,
        ..Response::default()
    }
}

impl Live {
    pub(crate) fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// The stack's doze.hcl.
    pub(crate) fn config(&self) -> &str {
        &self.config
    }

    pub(crate) fn version(&self) -> &str {
        &self.version
    }

    /// What is read before this process's environment.
    pub(crate) fn env(&self) -> &BTreeMap<String, String> {
        &self.env
    }

    pub(crate) fn front(&self) -> &Front {
        &self.front
    }
}
