//! What each block's data is and where (the `data` op), for `doze backup` and `doze restore`: a container's volumes, the
//! folder of a module or an app, the tasks that ran against it, and what is stopped while it is copied. It changes
//! nothing and wakes nothing.

use crate::Daemon;
use doze_backup::note::Barred;
use doze_control::{DataView, Response, fault};
use doze_engine::State;

/// The `data` op.
pub(crate) async fn answer(d: &Daemon, names: &[String]) -> Response {
    let mut data = Vec::new();
    for name in names {
        if let Err(why) = crate::share::bring_named(d, name).await {
            return crate::unary::failed(&why, "");
        }
        match of(d, name).await {
            Some(v) => data.push(v),
            None => {
                let why = format!("instance {name:?} is not declared");
                return crate::unary::failed(&why, fault::NOT_FOUND);
            }
        }
    }
    Response {
        ok: true,
        data,
        ..Response::default()
    }
}

async fn of(d: &Daemon, name: &str) -> Option<DataView> {
    let mut v = if let Some(share) = d.inner.uses.get(name) {
        DataView {
            kind: "shared".into(),
            container: share.name().to_owned(),
            ..DataView::default()
        }
    } else if let Some(block) = d.container(name) {
        // The engine is asked over its socket.
        let look = move || {
            // A `doze up` that would cut its first start asks until that is over.
            block.looks_now();
            block.data()
        };
        let asked = doze_os::task::apart("look", look).await;
        asked.unwrap_or_else(|why| DataView {
            kind: "container".into(),
            refused: why,
            ..DataView::default()
        })
    } else {
        folder_of(d, name)?
    };
    v.name = name.to_owned();
    v.sleeps = awake(d, name);
    at_work(d, &mut v);
    not_whole(d, &mut v);
    let e = d.engine().clone();
    let (tasks, its) = (e.tasks_needing(name), name.to_owned());
    // Each record is read from a file.
    let read = move || {
        let of = |t: String| {
            let rec = serde_json::to_value(e.task_record(&t)).unwrap_or_default();
            (t, rec)
        };
        doze_order::Keyed::keyed(tasks.into_iter().map(of))
    };
    v.tasks = d.heavy(read).await.unwrap_or_default();
    v.used_by = d
        .inner
        .shares
        .as_ref()
        .map(|s| s.used_by(&its))
        .unwrap_or_default();
    Some(v)
}

/// Whoever copies or replaces its data has its volumes open: that one is named.
fn at_work(d: &Daemon, v: &mut DataView) {
    if v.refused == crate::container::AT_WORK
        && let Some(who) = crate::hold::kept(d, &v.name)
    {
        v.refused = who;
    }
}

/// Why its data is not to be copied or replaced now, when a reset or a restore is not done with it.
fn not_whole(d: &Daemon, v: &mut DataView) {
    let block = d.container(&v.name);
    let its = block.as_ref().map(|p| p.want().container.as_str());
    let place = crate::reset_note::Place::of(&d.engine().stack());
    if let Some(why) = place.half_reset(&v.name, its) {
        v.refused = why;
        return;
    }
    match place.half_restored(&v.name, its) {
        Some(Barred::CutShort(why)) => v.half_restored = why,
        Some(why) => v.refused = why.why(),
        None => {}
    }
}

/// A block that keeps its data in a folder of doze's.
fn folder_of(d: &Daemon, name: &str) -> Option<DataView> {
    let e = d.engine();
    e.get(name)?;
    let label = d.label(name).unwrap_or_default();
    let (kind, module, version) = match d.module(name) {
        Some(_) => ("module", label.engine, label.version),
        None if e.is_task(name) => ("task", String::new(), String::new()),
        None => ("app", String::new(), String::new()),
    };
    Some(DataView {
        kind: kind.into(),
        module,
        version,
        folder: e.stack().cluster_dir(name).to_string_lossy().into_owned(),
        ..DataView::default()
    })
}

/// `name` and what works on its data, of what is awake or on its way there; no task, which runs when it is needed.
pub(crate) fn awake(d: &Daemon, name: &str) -> Vec<String> {
    use State::{Active, Booting, Crashing, Idle};
    let e = d.engine();
    let mut all = e.stack().users_of(name);
    all.push(name.to_owned());
    all.retain(|n| {
        let up = |i: doze_engine::Instance| matches!(i.state, Active | Idle | Booting | Crashing);
        !e.is_task(n) && !d.inner.uses.contains_key(n) && e.get(n).is_some_and(up)
    });
    all
}
