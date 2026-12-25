//! `add` and `remove` (Go's `daemon/dynamic.go`): an instance block wired into the running stack, and one taken out.
//!
//! A block is read alone through doze-config, as Go read it (references to other instances do not resolve, and the
//! error says to pass the value instead), and becomes what a block in doze.hcl becomes: the engine's service (module
//! instances planned through the catalog), its labels, its front. Something doze does not front and that runs by
//! itself (an app without a port, a supervised module) is started at once; a refused start undoes the add. A remove
//! is refused while another instance needs it (Go left the need dangling); `wipe` also deletes its data, sockets and
//! logs. Nothing here names a module.

use crate::catalog::Catalog;
use crate::front::Front;
use crate::{Daemon, entry};
use doze_config::{Instance, Kind, Spec};
use doze_control::{Response, fault};
use doze_engine::Cause;
use doze_engine::modules::ModuleInstance;
use doze_engine::stack::{Planner, Service};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

/// What a daemon needs to add instances: the catalog that loaded its stack, where doze.hcl is, and its front.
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

/// A block made ready to add.
struct Prepared {
    inst: Instance,
    service: Service,
    labels: crate::Labels,
    module: Option<Arc<ModuleInstance>>,
    supervised: bool,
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

/// Go's `looksLikeUnresolvedRef`: a block read alone names an instance that is not in it.
fn unresolved_ref(err: &str) -> bool {
    [
        "Unknown variable",
        "Variables not allowed",
        "no such variable",
        "There is no variable named",
        "reference to undeclared",
    ]
    .iter()
    .any(|s| err.contains(s))
}

/// Reads `block`, one instance in doze.hcl's words.
fn read(live: &Live, block: &str) -> Result<Instance, String> {
    let cat = &live.catalog;
    cat.retry_failed();
    let cfg = entry::parse_block(block, &live.config, &live.version, cat.as_ref(), live.env.clone())
        .map_err(|e| {
            if unresolved_ref(&e) {
                format!("a live-added service can't reference other services yet — pass the literal value instead (look it up with the client's Instance/Status): {e}")
            } else {
                format!("decoding block: {e}")
            }
        })?;
    let [inst] = <[Instance; 1]>::try_from(cfg.instances).map_err(|all| {
        format!(
            "expected exactly one module or app block, got {}",
            all.len()
        )
    })?;
    Ok(inst)
}

/// Builds what the engine and the views need of `inst` (on a blocking thread: the catalog asks modules), planned by
/// `by`, or by its module when it has none.
fn prepare(
    live: &Live,
    inst: Instance,
    by: Option<Arc<dyn Planner>>,
    declared: &[String],
    run_dir: &Path,
) -> Result<Prepared, String> {
    let cat = &live.catalog;
    if declared.contains(&inst.name) {
        return Err(format!("an instance named {:?} already exists", inst.name));
    }
    let supervised = inst.kind() == Kind::Module
        && cat
            .manifest_for(&inst.ty, &inst.version)
            .is_some_and(|m| m.supervised);
    let fronted = entry::fronted_one(&inst, cat, supervised, run_dir);
    let zone = live.front.zone();
    let grant = match &fronted {
        Some(f) => {
            let plan = zone.plan(std::slice::from_ref(f))?;
            Some(zone.grant(&plan, f, run_dir))
        }
        None => None,
    };
    let module = std::cell::RefCell::new(None);
    let planner = |i: &Instance| {
        if let Some(by) = &by {
            return by.clone();
        }
        let (p, mi) = crate::planners::module(cat, i, &doze_fetch::triple(), grant.as_ref());
        *module.borrow_mut() = mi;
        p
    };
    let wiring = doze_config::stack::Wiring {
        planner: &planner,
        outside: &|_| None,
        extra_env: BTreeMap::new(),
        fetch: cat.service_downloads(),
    };
    let names: BTreeSet<&str> = declared.iter().map(String::as_str).collect();
    let service = doze_config::stack::service(&inst, &wiring, &names);
    Ok(Prepared {
        labels: entry::label(&inst, cat, grant.as_ref()),
        inst,
        service,
        module: module.into_inner(),
        supervised,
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
    (l.name_only, l.localhost) = (live.front.name_only(name), live.front.localhost(name));
    l.name_held = live.front.zone().held(name).unwrap_or_default();
}

/// The `add` op: the new instance's view, or why it was not added.
pub(crate) async fn add(d: &Daemon, block: &str) -> Response {
    let Some(live) = d.inner.live.as_ref() else {
        return failed("this daemon cannot add instances".into(), "");
    };
    if block.trim().is_empty() {
        return failed("add needs a block".into(), "");
    }
    let (owned, text) = (d.clone(), block.to_owned());
    let inst = d
        .heavy(move || {
            let live = owned.inner.live.as_ref().ok_or_else(String::new)?;
            read(live, &text)
        })
        .await;
    let inst = match inst.and_then(|r| r) {
        Ok(inst) => inst,
        Err(err) => return failed(err, ""),
    };
    let name = inst.name.clone();
    if let Err(err) = put(d, live, inst, None).await {
        return failed(err, "");
    }
    let (labels, around) = (d.label(&name), d.around());
    let e = d.engine();
    let view = e
        .get(&name)
        .map(|i| crate::view::view(e, &i, labels.as_ref(), &around));
    Response {
        ok: true,
        instances: view.into_iter().collect(),
        ..Response::default()
    }
}

/// How an instance that is no block's is added.
pub(crate) struct RunAs {
    pub planner: Arc<dyn Planner>,
    /// Off from its first moment: nothing wakes it.
    pub off: bool,
    /// Its port on 127.0.0.1 beside its name, when it has one.
    pub localhost: Option<u16>,
}

/// Adds `inst`, which `run_as` plans, to the running stack.
///
/// # Errors
/// Why it was not added; nothing of it is left.
pub(crate) async fn add_planned(d: &Daemon, inst: Instance, run_as: RunAs) -> Result<(), String> {
    let Some(live) = d.inner.live.as_ref() else {
        return Err("this daemon cannot add instances".into());
    };
    put(d, live, inst, Some(run_as)).await
}

/// Runs `inst` in the place of the one of its name, which is stopped; its front stays open, with the port it has. Between
/// the two `meanwhile` is called.
///
/// # Errors
/// Why it was not: before the old one was stopped, and then nothing changed; or after, and then neither is there.
pub(crate) async fn replace_planned(
    d: &Daemon,
    inst: Instance,
    run_as: RunAs,
    meanwhile: impl FnOnce(),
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
            let mut p = prepare(live, inst, Some(run_as.planner), &declared, &run_dir)?;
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
    meanwhile();
    if let Err(err) = e.add_declared(p.service, doze_config::stack::node(&p.inst)) {
        forget(d, &name);
        return Err(err.to_string());
    }
    crate::write(&d.inner.labels).insert(name.clone(), p.labels.clone());
    if let Err(err) = settle(d, &p.inst, &p.labels, p.supervised, off).await {
        undo(d, &name).await;
        return Err(err);
    }
    Ok(())
}

async fn put(d: &Daemon, live: &Live, inst: Instance, run_as: Option<RunAs>) -> Result<(), String> {
    let e = d.engine();
    let stack = e.stack();
    // The engine's instances and the config's disabled ones (a name doze.hcl uses is taken either way).
    let mut declared: Vec<String> = stack.services.iter().map(|s| s.name.clone()).collect();
    declared.extend(d.labels().into_keys());
    declared.sort();
    declared.dedup();
    let run_dir = stack.run_dir();
    let off = run_as.as_ref().is_some_and(|r| r.off);
    let localhost = run_as.as_ref().and_then(|r| r.localhost);
    let owned = d.clone();
    let p = d
        .heavy(move || {
            let live = owned.inner.live.as_ref().ok_or_else(String::new)?;
            let mut p = prepare(live, inst, run_as.map(|r| r.planner), &declared, &run_dir)?;
            crate::own_url::from_inside(&mut p.labels, &p.inst, &owned.engine().stack().name);
            if let Some(f) = p.fronted.as_mut().filter(|_| localhost.is_some()) {
                f.localhost = localhost;
            }
            Ok::<_, String>(p)
        })
        .await??;
    let name = p.inst.name.clone();
    let _held = d.claim(&name, "added")?;
    e.add_declared(p.service, doze_config::stack::node(&p.inst))
        .map_err(|e| e.to_string())?;
    crate::write(&d.inner.labels).insert(name.clone(), p.labels.clone());
    if let Some(mi) = p.module {
        crate::write(&d.inner.modules).insert(name.clone(), mi);
    }
    if let Err(err) = settle(d, &p.inst, &p.labels, p.supervised, off).await {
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
    } else if starts_by_itself(&p.inst, p.supervised)
        && let Err(err) = e.wake(&name, Cause::Command).await
    {
        undo(d, &name).await;
        return Err(format!("booting {name:?}: {err}"));
    }
    Ok(())
}

/// What runs once added: enabled, not a task, not fronted (that is the caller's), and an app or service, or a module
/// its module supervises (Go's `Supervised`).
fn starts_by_itself(i: &Instance, supervised: bool) -> bool {
    i.enabled
        && match &i.spec {
            Spec::Command(_) => i.kind() != Kind::Task,
            _ => supervised,
        }
}

/// What a block in doze.hcl would be: a disabled one is out of the run (Go's config skipped it; here it is shown and
/// woken by nothing), and a module doze must front needs an address (Go: "needs a client-facing port").
async fn settle(
    d: &Daemon,
    inst: &Instance,
    labels: &crate::Labels,
    supervised: bool,
    off: bool,
) -> Result<(), String> {
    if !inst.enabled || off {
        d.engine()
            .set_off(&inst.name, true)
            .await
            .map_err(|e| e.to_string())?;
    }
    let fronted_module = inst.kind() == Kind::Module && !supervised;
    if inst.enabled && fronted_module && labels.endpoint.is_empty() {
        return Err(format!(
            "engine {:?} needs a client-facing port — set one on the block",
            inst.ty
        ));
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
    crate::write(&d.inner.modules).remove(name);
}

/// The `remove` op: stops `name`, closes its front, forgets it; with `wipe`, deletes its data, sockets and logs.
pub(crate) async fn remove(d: &Daemon, name: &str, wipe: bool) -> Response {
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
    let module = d.module(name);
    if let Err(err) = e.remove(name).await {
        return failed(err.to_string(), "");
    }
    forget(d, name);
    // Its containers: removed with its data, else stopped (it is gone, so nothing would stop them later).
    match (wipe, module) {
        (true, mi) => crate::container::for_modules::remove_owned_by(mi).await,
        (false, Some(mi)) => crate::container::for_modules::stop_one(&mi).await,
        (false, None) => {}
    }
    if wipe {
        // Data folders and logs can be many files: on a blocking thread.
        let (e, name) = (e.clone(), name.to_owned());
        let wiped = d.heavy(move || wipe_all(&e, &name)).await;
        if let Err(err) = wiped.and_then(|r| r) {
            return failed(err, "");
        }
    }
    Response {
        ok: true,
        ..Response::default()
    }
}

/// Deletes `name`'s data, sockets and logs. It blocks.
fn wipe_all(e: &doze_engine::Engine, name: &str) -> Result<(), String> {
    let stack = e.stack();
    for dir in [stack.cluster_dir(name), stack.run_dir().join(name)] {
        match std::fs::remove_dir_all(&dir) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("removing {}: {err}", dir.display()));
            }
            _ => {}
        }
    }
    e.logs()
        .remove(name)
        .map_err(|err| format!("removing the logs of {name:?}: {err}"))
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
