//! Containers that several projects use: one of each name, run by a daemon of its own that no project and no file
//! declares (docs/shared-containers.md). What is in a container is the projects' business; nothing here knows any image.
//!
//! - `store.rs`: which are shared, made with what, and used by whom, in `shares.json`, the one record.
//! - `kept.rs`: the settings of one as they are there, readable or not.
//! - `project.rs`: which project asks, and which are gone.
//! - `judge.rs`: what an ask gets, as a table. What one is made with, and what two of those differ in, is doze-config's.
//! - `listed.rs`: each change of the record; where a container listens.
//! - `shares.rs`: the record, which of them run here, and which projects are connected.
//! - `fresh.rs`: which data one has, and nobody let in to new data too early.
//! - `maker.rs`, `planner.rs`: how one is run.
//! - `host.rs`: one added to this daemon while it runs, changed, and brought back at its start.
//! - `absent.rs`: one of the record that cannot be here: seen all the same, and tried again.
//! - `answer.rs`: the control socket's `share.` ops.
//! - `reached.rs`: where a project is told to reach one: its name, or a port on 127.0.0.1.
//! - `recalled.rs`: where a project that runs says it was told, for when the record is gone.
//! - `unseen.rs`: which of its data one would lose sight of with other settings.
//! - `on_disk.rs`: what an ask would get, and which there are, while nobody runs them.
//! - `of_record.rs`: those on the record, for who looks at them before they run here.
//! - `gone.rs`: one deleted, and one emptied.
//! - `login.rs`: it makes room for one that may open the containers engine's socket, when it may not.
//! - `leave.rs`: a newer doze's daemon takes this one's place, when nobody uses it.
//! - `unused.rs`: it ends by itself, when nobody used them for a while.
//! - `words.rs`: every sentence about them.
//!
//! And what every project's own daemon does with them:
//!
//! - `hidden.rs`: that daemon found, or started, by another stack's.
//! - `using.rs`: what another stack's daemon asks of it, and when.
//! - `again.rs`: that daemon started again by the others after it crashed.
//! - `renewed.rs`: what that stack does when the data in one is new.
//! - `moved.rs`: what it does when one is not where it was.
//! - `brought_back.rs`: the apps that were stopped for it, until each runs again.
//! - `users.rs`: what of that stack uses one, stopped.
//! - `told.rs`: which of them a stack uses, told to that daemon.

mod absent;
mod again;
mod answer;
mod brought_back;
#[cfg(all(test, unix))]
mod change_tests;
// Its containers are `/bin/sh`, and no daemon runs on Windows yet: there only what it says of settings is used.
#[cfg(test)]
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) mod fake;
mod fresh;
mod gone;
mod hidden;
mod host;
mod judge;
mod kept;
mod leave;
mod listed;
mod login;
mod maker;
mod moved;
mod of_record;
mod on_disk;
mod own_name;
mod placed_ports;
mod planner;
pub(crate) mod project;
mod reached;
mod recalled;
mod renewed;
mod shares;
#[cfg(all(test, unix))]
mod stand_in;
mod store;
mod surroundings;
mod told;
mod unseen;
mod unused;
mod users;
mod using;
mod words;

pub(crate) use absent::bring_named;
pub(crate) use answer::{answer, connected};
#[cfg(test)]
pub(crate) use fake::record;
pub(crate) use gone::remove;
pub(crate) use hidden::Hidden;
pub use hidden::ask_daemon;
pub(crate) use host::Host;
pub(crate) use leave::{LEAVING, leaving, stop};
pub(crate) use of_record::of_record;
pub(crate) use on_disk::on_record;

pub(crate) use moved::Waiting;
pub use on_disk::{OnDisk, events_on_disk, judge_on_disk, list_on_disk};
pub use planner::SharedPlanner;
pub use shares::{Limits, Shares};
pub(crate) use surroundings::passed;
pub(crate) use told::Told;
pub use told::{owed_goodbye, say_goodbye};
pub(crate) use unseen::in_words as unseen_in_words;
pub(crate) use using::{AsTold, Joins, Share, Uses, asks, in_words};
pub(crate) use words::in_its_words;

use crate::front::Front;
use doze_config::Config;
use doze_control::{Op, Request, Response};
use std::path::{Path, PathBuf};
use tokio::task::JoinSet;

/// Before the daemon `d` answers anybody: every container it has for others is here, and those its project uses no more are
/// let go of. What it does with those it uses goes on until what this answers is dropped.
///
/// The front of a project that uses one takes connections last. A connection wakes an app, and an app that is awake on a
/// container's data is one that the daemon which runs the container has to wait for when the data becomes new: it does so
/// for a project that is connected.
pub(crate) async fn begin(
    d: &crate::Daemon,
    hidden: Hidden,
    told: Told,
    front: &Front,
) -> JoinSet<()> {
    if d.inner.uses.is_empty() {
        front.take();
    }
    host::bring_all(d).await;
    told.settle(&hidden).await;
    let (tasks, connected) = again::watch(d, hidden, told);
    connected.first().await;
    front.take();
    tasks
}

/// `op` on the shared container `req` names, when it is done otherwise than on any stack's; `None`: it is not.
pub(crate) async fn of_its_own(d: &crate::Daemon, op: Op, req: &Request) -> Option<Response> {
    if let Some(done) = absent::on_absent(d, op, &req.db).await {
        return Some(done);
    }
    Some(match op {
        Op::Reset => gone::reset(d, &req.db, req.agreed.clone()).await,
        Op::ResetPlan => gone::reset_plan(d, &req.db).await,
        _ => return None,
    })
}

/// Whether `cfg` is what the daemon of the shared containers starts with. A project's file that would pass for it is not
/// loaded.
pub(crate) fn is_host(cfg: &Config) -> bool {
    doze_projects::shared::is_config(Path::new(&cfg.home), Path::new(&cfg.path))
}

impl crate::Daemon {
    /// The daemon of the shared containers, when `cfg` is what that one starts with; any other as it is. Before
    /// [`crate::Daemon::serve`] and before it is cloned.
    pub(crate) fn sharing_if(self, cfg: &Config, program: PathBuf) -> Self {
        if !is_host(cfg) {
            return self;
        }
        let maker = maker::InEngine {
            cfg: cfg.clone(),
            program,
        };
        let dir = Path::new(&cfg.data_dir);
        let shares = Shares::new(doze_fs::fs::RealFs, dir, Limits::default());
        self.sharing(shares, Box::new(maker))
    }
}
