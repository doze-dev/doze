//! What a reset of an instance would delete and leave, deleting nothing: the `resetplan` op, for the question before a
//! reset and its dry run, and the same from doze.hcl alone while no daemon runs ([`declared`]). Made by the rule the
//! reset itself goes by (`container::reset`), so the question names what then goes. It wakes nothing.

use crate::Daemon;
use crate::container::ContainerPlanner;
use crate::container::reset::Found;
use crate::reset_note::{self, Owing, Place};
use doze_control::{ResetItemView, ResetView, Response, fault};
use doze_engine::tasks::RanAgainst;
use std::path::{Path, PathBuf};

/// The `resetplan` op.
pub(crate) async fn answer(d: &Daemon, name: &str) -> Response {
    // Another daemon's: nothing here knows what is in it.
    if let Some(share) = d.inner.uses.get(name) {
        return Response {
            error: doze_engine::outside::Outside::not_ours(share.as_ref()),
            ..Response::default()
        };
    }
    if d.engine().get(name).is_none() {
        return Response {
            error: format!("instance {name:?} is not declared"),
            code: fault::NOT_FOUND.into(),
            ..Response::default()
        };
    }
    Response {
        ok: true,
        reset: Some(of(d, name).await.view),
        ..Response::default()
    }
}

/// A plan, and what of it nobody has to have agreed to.
pub(crate) struct Plan {
    pub(crate) view: ResetView,
    /// What was made since doze started and never ran ([`Found`]).
    pub(crate) fresh: Vec<String>,
}

impl From<ResetView> for Plan {
    fn from(view: ResetView) -> Plan {
        let fresh = Vec::new();
        Plan { view, fresh }
    }
}

/// What a reset of `name` would do now.
pub(crate) async fn of(d: &Daemon, name: &str) -> Plan {
    let data = d.engine().stack().cluster_dir(name);
    let Some(block) = d.container(name) else {
        return folder_only(&data).into();
    };
    let (e, its) = (d.engine().clone(), name.to_owned());
    // The engine is asked over its socket, and files are read: on a blocking thread.
    d.heavy(move || of_container(&block, block.place(), &Tasks::of(&e, &its)))
        .await
        .unwrap_or_else(|why| refused(why).into())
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
            ran: doze_engine::tasks::ran_against(
                &doze_config::stack::nodes(cfg),
                name,
                &a.tasks,
                |_| false,
            ),
            awake: Vec::new(),
        })
        .map_err(|err| no_record(&err));
    Some(of_container(&block, block.place(), &tasks).view)
}

fn of_container(block: &ContainerPlanner, place: &Place, tasks: &Result<Tasks, String>) -> Plan {
    let tasks = match tasks {
        Ok(tasks) => tasks,
        Err(why) => return refused(why.clone()).into(),
    };
    let want = block.want();
    let owing = place.owing(&want.block, Some(&want.container));
    if let Some(why) = owing.no_place() {
        return refused(why).into();
    }
    match block.reset_plan(&owing.owed(), !owing.asked_here()) {
        Ok(found) => {
            let fresh = found.fresh.clone();
            let mut view = view(found);
            Folders::of(place, &owing, &want.block).say(&mut view);
            tasks.put(&mut view);
            Plan { view, fresh }
        }
        Err(why) => refused(why).into(),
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

    /// Has every task that ran against the data of `name` run again: before any of it goes, and once `path` says that it
    /// does. When they cannot be told nothing is deleted, and `path` is struck out if it is `new`.
    pub(crate) fn tell(
        &self,
        e: &doze_engine::Engine,
        name: &str,
        path: &Path,
        new: bool,
    ) -> Result<(), String> {
        let Err(err) = e.data_is_new(name) else {
            return Ok(());
        };
        let struck = if new {
            reset_note::remove(path)
        } else {
            Ok(())
        };
        let more = struck.err().map(|err| format!("; {err}"));
        Err(format!(
            "the tasks that ran against it could not be told to run again: {err}{}",
            more.unwrap_or_default()
        ))
    }

    /// Those that run again, and what has to be restarted for it, when the instance starts empty, and those that are done
    /// and stay so though it does; else all that are done, since what they did may still be there.
    pub(crate) fn put(&self, v: &mut ResetView) {
        if v.empty {
            v.again.clone_from(&self.ran.again);
            v.restart.clone_from(&self.awake);
            v.through.clone_from(&self.ran.through);
        } else {
            v.again = [&self.ran.done[..], &self.ran.through].concat();
        }
    }
}

/// Why nothing is deleted while the record of what ran does not read. The tasks that ran against the data are marked
/// in it: left as they are they would be `done` for good.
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
/// before, and doze may have made the container again since). `None`: all of it is. `fresh`: what was made since and
/// never ran, which is no loss; a daemon started for this very reset makes the container before it is asked.
pub(crate) fn not_agreed(
    deletes: &[ResetItemView],
    agreed: &[String],
    fresh: &[String],
) -> Option<String> {
    let more = ResetView {
        deletes: deletes
            .iter()
            .filter(|i| !agreed.contains(&i.name) && !fresh.contains(&i.name))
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

/// The folders under doze's home that a reset of a container's block has to do with. A container writes to its volumes, so
/// what is in them is not its: a module or an app of that name filled it, and a person who is asked about a container
/// does not think of that. Only doze's own notes on the volumes go, unsaid, with the volumes.
pub(crate) struct Folders {
    all: Vec<PathBuf>,
    /// The one that a reset of what the block was still has to delete, by its mark.
    owed: Option<PathBuf>,
}

impl Folders {
    pub(crate) fn of(place: &Place, owing: &Owing, block: &str) -> Folders {
        Folders {
            all: place.folders(owing, block),
            owed: owing.mark.is_some().then(|| place.data(block)),
        }
    }

    /// Says which goes and which stay.
    pub(crate) fn say(&self, view: &mut ResetView) {
        for f in &self.all {
            let Some(held) = folder_held(f) else {
                continue;
            };
            if self.owed.as_ref() == Some(f) {
                view.deletes.push(held);
            } else if view.leaves.iter().all(|l| l.name != held.name) {
                view.leaves.push(held.because(NOT_THE_CONTAINERS));
            }
        }
    }

    /// Deletes what goes.
    pub(crate) fn delete(&self) -> Result<(), String> {
        for f in &self.all {
            match self.owed.as_ref() == Some(f) {
                true => crate::wipe::remove_folder("data", f)?,
                false => crate::wipe::remove_notes(f)?,
            }
        }
        Ok(())
    }
}

/// Why what a folder holds is left.
pub(crate) const NOT_THE_CONTAINERS: &str = "the container did not write what is in it";

/// The folder `data`, when it holds anything but doze's notes.
pub(crate) fn folder_held(data: &Path) -> Option<ResetItemView> {
    let mut all = std::fs::read_dir(data).ok()?.filter_map(Result::ok);
    let held = all.any(|f| !crate::container::first_start::is_note(&f.file_name()));
    held.then(|| ResetItemView::new("folder", &data.to_string_lossy()))
}
