//! One container for several projects that name the same image: each has a part of it that is its own
//! (docs/port/containers/stack-block.md, "One project's part"). Only one daemon has any of this, doze's own for the shared
//! containers, which no project and no file declares.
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

mod answer;
mod ask;
#[cfg(test)]
mod fake;
mod host;
pub mod inside;
mod key;
mod leave;
mod listed;
mod parts;
mod planner;
mod recipe;
mod state;
mod store;
mod whole;
mod words;

pub(crate) use answer::answer;
pub(crate) use host::{Host, bring_all};
pub(crate) use leave::{LEAVING, stop};
pub use parts::{Limits, Parts, Sharing};
pub use planner::SharedPlanner;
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
