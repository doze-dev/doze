//! One container for several projects that name the same image: each has a part of it that is its own
//! (docs/port/containers/stack-block.md, "One project's part"). Only one daemon has any of this, doze's own for the shared
//! containers, which no project and no file declares; but for the last seven, which are every project's daemon's.
//!
//! - `store.rs`: which containers are shared and who has a part, in `shares.json`, the one record.
//! - `key.rs`: which of them an image is.
//! - `listed.rs`: a container on the record, and off it.
//! - `recipe.rs`: what one is made of.
//! - `host.rs`: one added to this daemon while it runs, and taken out.
//! - `ask.rs`: whose part a record is, and which number is free.
//! - `state.rs`: what is due for a part, as a table.
//! - `inside.rs`: what is asked of the container: which data it has, a command run in it.
//! - `parts.rs`: does what is due.
//! - `planner.rs`: when: each time the container became ready.
//! - `answer.rs`: the control socket's `share.` ops.
//! - `leave.rs`: a newer doze's daemon takes this one's place, when nobody uses it.
//! - `whole.rs`: all of a container's data deleted.
//! - `words.rs`: every sentence about a part.
//! - `hidden.rs`: that daemon found, or started, by another stack's.
//! - `using.rs`: what another stack's daemon asks of it, and when.
//! - `again.rs`: that daemon started again by the others after it crashed.
//! - `renewed.rs`: what that stack does when the data in one is new.
//! - `moved.rs`: what it does when one is not where it was.
//! - `users.rs`: what of that stack uses one, stopped.
//! - `told.rs`: which of them a stack uses, told to that daemon.

mod again;
mod answer;
mod ask;
#[cfg(test)]
mod fake;
mod hidden;
mod host;
pub mod inside;
mod key;
mod leave;
mod listed;
mod moved;
mod parts;
mod planner;
mod recipe;
mod renewed;
mod state;
#[cfg(all(test, unix))]
mod stand_in;
mod store;
mod told;
mod users;
mod using;
mod whole;
mod words;

pub(crate) use again::watch;
pub(crate) use answer::answer;
pub(crate) use hidden::Hidden;
pub(crate) use host::{Host, bring_all};
pub(crate) use leave::{LEAVING, stop};
pub use parts::{Limits, Parts, Sharing};
pub use planner::SharedPlanner;
pub(crate) use told::Told;
pub(crate) use using::{Joins, Uses, asks, differs};
pub(crate) use whole::reset_all;

use doze_config::Config;
use std::path::{Path, PathBuf};

/// Whether `cfg` is what the daemon of the shared containers starts with. A project's file that would pass for it is not
/// loaded.
pub(crate) fn is_host(cfg: &Config) -> bool {
    doze_projects::shared::is_config(Path::new(&cfg.home), Path::new(&cfg.path))
}

impl crate::Daemon {
    /// The daemon of the shared containers, when `cfg` is what that one starts with; any other as it is. Before
    /// [`crate::Daemon::serve`] and before it is cloned.
    ///
    /// # Errors
    /// A recipe of this doze cannot be read.
    pub(crate) fn sharing_if(self, cfg: &Config, program: PathBuf) -> Result<Self, String> {
        if !is_host(cfg) {
            return Ok(self);
        }
        let maker = recipe::FromRecipes {
            recipes: doze_config::recipes::doze()?,
            cfg: cfg.clone(),
            program,
        };
        let dir = Path::new(&cfg.data_dir);
        let parts = Parts::new(doze_fs::fs::RealFs, dir, Limits::default());
        Ok(self.sharing(parts, Box::new(maker)))
    }
}
