//! Containers that several projects use: one of each name, run by a daemon of its own that no project and no file
//! declares (docs/port/containers/shared.md). What is in a container is the projects' business; nothing here knows any image.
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
//! - `on_disk.rs`: what an ask would get, and which there are, while nobody runs them.
//! - `gone.rs`: one deleted, and one emptied.
//! - `leave.rs`: a newer doze's daemon takes this one's place, when nobody uses it.
//! - `unused.rs`: it ends by itself, when nobody used them for a while.
//! - `words.rs`: every sentence about them.

mod absent;
mod answer;
#[cfg(test)]
mod fake;
mod fresh;
mod gone;
mod host;
mod judge;
mod kept;
mod leave;
mod listed;
mod maker;
mod on_disk;
mod planner;
mod project;
mod reached;
mod shares;
mod store;
mod unused;
mod words;

pub(crate) use answer::{answer, connected};
pub(crate) use host::{Host, bring_all};
pub(crate) use leave::{LEAVING, stop};
pub use on_disk::{OnDisk, judge_on_disk, list_on_disk};
pub use planner::SharedPlanner;
pub use shares::{Limits, Shares};
pub(crate) use words::in_its_words;

use doze_config::Config;
use doze_control::{Op, Request, Response};
use std::path::{Path, PathBuf};

/// `op` on the shared container `req` names, when it is done otherwise than on any stack's; `None`: it is not.
pub(crate) async fn of_its_own(d: &crate::Daemon, op: Op, req: &Request) -> Option<Response> {
    if let Some(done) = absent::on_absent(d, op, &req.db).await {
        return Some(done);
    }
    Some(match op {
        Op::Reset => gone::reset(d, &req.db, req.agreed.clone()).await,
        Op::ResetPlan => gone::reset_plan(d, &req.db).await,
        Op::Remove => gone::remove(d, req).await,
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
