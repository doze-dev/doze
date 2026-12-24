//! What a reset of an instance would delete and leave, deleting nothing: the `resetplan` op, for the question before a
//! reset and its dry run, and the same from doze.hcl alone while no daemon runs ([`declared`]). Made by the rule the
//! reset itself goes by (`container::reset`), so the question names what then goes. It wakes nothing.

use crate::Daemon;
use crate::admin::{owed_of, resetting_note};
use crate::container::ContainerPlanner;
use crate::container::reset::{Found, Owed};
use doze_control::{ResetItemView, ResetView, Response, fault};
use doze_engine::tasks::{Node, RanAgainst};
use std::collections::BTreeMap;
use std::path::Path;

/// The `resetplan` op.
pub(crate) async fn answer(d: &Daemon, name: &str) -> Response {
    if d.engine().get(name).is_none() {
        return Response {
            error: format!("instance {name:?} is not declared"),
            code: fault::NOT_FOUND.into(),
            ..Response::default()
        };
    }
    Response {
        ok: true,
        reset: Some(of(d, name).await),
        ..Response::default()
    }
}

/// What a reset of `name` would do now.
pub(crate) async fn of(d: &Daemon, name: &str) -> ResetView {
    let data = d.engine().stack().cluster_dir(name);
    let Some(block) = d.container(name) else {
        return folder_only(&data);
    };
    let (e, its) = (d.engine().clone(), name.to_owned());
    // The engine is asked over its socket, and files are read: on a blocking thread.
    d.heavy(move || of_container(&block, &data, &Tasks::of(&e, &its)))
        .await
        .unwrap_or_else(refused)
}

/// The same of `name` in `cfg`, for a caller with no daemon to ask. `None`: no such instance.
#[must_use]
pub fn declared(cfg: &doze_config::Config, name: &str) -> Option<ResetView> {
    let i = cfg.instance(name)?;
    let data = std::path::PathBuf::from(cfg.cluster_dir(name));
    let Some(block) = ContainerPlanner::new(cfg, i, "doze".into()) else {
        return Some(folder_only(&data));
    };
    // No daemon runs, so no task is at work, and nothing is awake.
    let tasks = doze_engine::applied::Applied::load(&cfg.state_file())
        .map(|a| Tasks {
            ran: doze_engine::tasks::ran_against(&nodes(cfg), name, &a.tasks, |_| false),
            awake: Vec::new(),
        })
        .map_err(|err| no_record(&err));
    Some(of_container(&block, &data, &tasks))
}

/// What doze.hcl declares, for the rule of which tasks run again: the same as the engine's stack has.
fn nodes(cfg: &doze_config::Config) -> BTreeMap<String, Node> {
    let node = |i: &doze_config::Instance| Node {
        needs: i.deps.iter().map(|d| d.name.clone()).collect(),
        task: i.kind() == doze_config::Kind::Task,
        manual: matches!(&i.spec, doze_config::Spec::Command(c) if c.manual),
    };
    let all = cfg.instances.iter();
    all.map(|i| (i.name.clone(), node(i))).collect()
}

fn of_container(block: &ContainerPlanner, data: &Path, tasks: &Result<Tasks, String>) -> ResetView {
    let tasks = match tasks {
        Ok(tasks) => tasks,
        Err(why) => return refused(why.clone()),
    };
    let owed: Owed = owed_of(&resetting_note(data)).unwrap_or_default();
    match block.reset_plan(&owed) {
        Ok(found) => {
            let mut v = view(found);
            v.deletes.extend(folder_held(data));
            tasks.put(&mut v);
            v
        }
        Err(why) => refused(why),
    }
}

/// The tasks a reset has to do with.
pub(crate) struct Tasks {
    ran: RanAgainst,
    /// What is awake and needs one that runs again.
    awake: Vec<String>,
}

impl Tasks {
    /// While a daemon runs. It reads a file. `Err`: why nothing may be deleted.
    pub(crate) fn of(e: &doze_engine::Engine, name: &str) -> Result<Tasks, String> {
        let ran = e.tasks_ran_against(name).map_err(|err| no_record(&err))?;
        Ok(Tasks {
            awake: e.awake_needing(&ran.again),
            ran,
        })
    }

    /// Those that run again, and what has to be restarted for it, when the instance starts empty; else those that are
    /// done and stay so, since what they did may still be there.
    pub(crate) fn put(&self, v: &mut ResetView) {
        if v.empty {
            v.again.clone_from(&self.ran.again);
            v.restart.clone_from(&self.awake);
        } else {
            v.again.clone_from(&self.ran.done);
        }
    }
}

/// Why nothing is deleted while the record of what ran does not read. The tasks that ran against the data are marked in
/// it once the data is gone: found broken only then, it would leave them `done` for good.
fn no_record(err: &std::io::Error) -> String {
    format!(
        "{err}. That file says which tasks ran against this data: mend it, or move it away (doze then runs every task, and applies what modules declare, again)"
    )
}

fn refused(why: String) -> ResetView {
    ResetView {
        refused: why,
        ..ResetView::default()
    }
}

/// An instance that is no container: its data folder.
fn folder_only(data: &Path) -> ResetView {
    ResetView {
        deletes: vec![ResetItemView::new("folder", &data.to_string_lossy())],
        empty: true,
        ..ResetView::default()
    }
}

/// What the engine had of a block's, as the wire says it.
pub(crate) fn view(found: Found) -> ResetView {
    ResetView {
        deletes: found.deletes,
        leaves: found.leaves,
        empty: found.empty,
        ..ResetView::default()
    }
}

/// Why nothing is deleted when some of `deletes` is not in what the person `agreed` to (the list was made a moment
/// before, and doze may have made the container again since). `None`: all of it is, or no list was sent.
pub(crate) fn not_agreed(deletes: &[ResetItemView], agreed: Option<&[String]>) -> Option<String> {
    let agreed = agreed?;
    let more = ResetView {
        deletes: deletes
            .iter()
            .filter(|i| !agreed.contains(&i.name))
            .cloned()
            .collect(),
        ..ResetView::default()
    };
    (!more.deletes.is_empty()).then(|| {
        format!(
            "it would also delete {}, which was not in what you agreed to: ask for the reset again to see what it deletes now",
            more.words().deletes_said(None)
        )
    })
}

/// The block's folder under doze's home, when it holds anything: a container writes to its volumes, so it seldom does.
pub(crate) fn folder_held(data: &Path) -> Option<ResetItemView> {
    let held = std::fs::read_dir(data).ok()?.next().is_some();
    held.then(|| ResetItemView::new("folder", &data.to_string_lossy()))
}
