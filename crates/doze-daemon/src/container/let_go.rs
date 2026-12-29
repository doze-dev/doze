//! A person lets go of another project that has a container of this one's names (`namesake.rs`): its folder is there with
//! no doze.hcl, so nothing there can say any more that it uses it, and doze does not decide it alone. The container and
//! its data are this project's from then on, by the note.
//!
//! It is asked at a terminal, by itself: a yes to a start or to a reset says nothing of another project.

use super::namesake::{Other, Whose};
use super::{ContainerPlanner, engine};
use doze_config::Config;
use doze_projects::StackKey;
use std::path::PathBuf;
use std::time::Duration;

/// How long the engine may take to say whether there is anything to take; past it, it is asked about all the same.
const ASKED_WITHIN: Duration = Duration::from_millis(250);

/// A container that a project without a doze.hcl has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// The block here.
    pub block: String,
    pub container: String,
    /// That the folder has no doze.hcl.
    pub said: String,
    /// Its stack's daemon runs still: this one.
    pub runs: Option<u32>,
    folder: PathBuf,
}

/// What the question is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// A start, which is refused only what is known to be the other's.
    Start,
    /// A reset, which is refused what may be the other's too.
    Reset,
}

/// The containers of the blocks `names` of `cfg` that such a project has.
#[must_use]
pub fn held(cfg: &Config, names: &[String], asked: Asked) -> Vec<Held> {
    let own = cfg.instances.iter().filter(|i| names.contains(&i.name));
    own.filter_map(|i| ContainerPlanner::new(cfg, i, PathBuf::new()))
        .filter_map(|p| p.held(asked))
        .collect()
}

/// Notes that they are this project's.
///
/// # Errors
/// One is not the other's to let go of any more (its doze.hcl is back), or it cannot be written down.
pub fn take(cfg: &Config, held: &[Held], asked: Asked) -> Result<(), String> {
    for h in held {
        let planner = cfg
            .instances
            .iter()
            .find(|i| i.name == h.block)
            .and_then(|i| ContainerPlanner::new(cfg, i, PathBuf::new()));
        let Some(p) = planner else {
            continue;
        };
        let _turn = p.turn();
        if p.held(asked).as_ref() != Some(h) {
            return Err(format!(
                "the container {} was not taken: the project in {} is not as it was",
                h.container,
                h.folder.display()
            ));
        }
        p.note_here()
            .map_err(|e| format!("the container {} was not taken: {e}", h.container))?;
    }
    Ok(())
}

impl ContainerPlanner {
    fn held(&self, asked: Asked) -> Option<Held> {
        let other: Other = match self.whose() {
            Whose::Theirs(o) => o,
            Whose::Unknown(o) if asked == Asked::Reset => o,
            _ => return None,
        };
        if !other.has_no_file() {
            return None;
        }
        // With nothing there, there is nothing of the other's to take.
        let has = engine::find(&self.socket, &self.want, ASKED_WITHIN);
        if has.is_ok_and(|has| has.is_empty()) {
            return None;
        }
        let key = StackKey::for_config(&self.home, &other.folder().join("doze.hcl"));
        let runs = doze_projects::daemon_pid(&key).filter(|p| p.alive);
        Some(Held {
            block: self.want.block.clone(),
            container: self.want.container.clone(),
            said: other.no_file(&self.want.stack),
            runs: runs.map(|p| p.pid),
            folder: other.folder().to_path_buf(),
        })
    }
}

#[cfg(all(test, unix))]
#[path = "let_go_tests.rs"]
mod tests;
