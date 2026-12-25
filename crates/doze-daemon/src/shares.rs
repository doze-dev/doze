//! A stack's `use` blocks (its parts of the shared stack's containers) against what this doze can do for them. It
//! cannot ask the shared stack yet, so a stack that has one is not started: its apps would be sent nowhere.
//!
//! The daemon refuses such a stack when it loads it; `doze up` asks [`refused`] first, before it stops the daemon that
//! runs the stack now. Both say it in the words here.

use doze_config::{Config, Spec};

/// What to do about a stack this doze does not start for a `use`.
pub const FIX: &str = "take the block out, and declare a container of this stack's own";

/// Why a stack that uses the shared container `container` is not started.
#[must_use]
pub fn why(container: &str) -> String {
    format!("this doze cannot give a stack a part of the shared container {container:?} yet")
}

/// Why `cfg` would not start for one of its `use` blocks, the first one, named; `None` when it has none.
#[must_use]
pub fn refused(cfg: &Config) -> Option<String> {
    cfg.instances.iter().find_map(|i| match &i.spec {
        Spec::Use(u) => Some(format!("{}: {}", i.title(), why(&u.container))),
        _ => None,
    })
}
