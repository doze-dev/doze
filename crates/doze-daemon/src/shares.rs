//! A stack's shared containers (`shared = true`) against what this doze can do for them. It cannot run one for several
//! projects yet, so a stack that has one is not started: its apps would be sent nowhere.
//!
//! The daemon refuses such a stack when it loads it; `doze up` asks [`refused`] first, before it stops the daemon that
//! runs the stack now. Both say it in the words here.

use doze_config::Config;

/// Why a stack with one is not started.
pub const NOT_YET: &str = "this doze cannot run one container for several projects yet";

/// What to do about it.
pub const FIX: &str =
    "take shared = true out, and give the container its port: it is then this project's own";

/// Why `cfg` would not start for one of its shared containers, the first one, named; `None` when it has none.
#[must_use]
pub fn refused(cfg: &Config) -> Option<String> {
    let first = cfg.instances.iter().find(|i| i.shared().is_some())?;
    Some(format!("{}: {NOT_YET}", first.title()))
}
