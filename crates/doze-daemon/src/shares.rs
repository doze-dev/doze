//! Whether a stack can have the shared containers its doze.hcl asks for, as doze's daemon for them says. `doze up` asks before
//! it stops the daemon that runs the stack now: the new one asks the same as it reads doze.hcl.
//!
//! [`refused`] changes nothing. [`change`] is for the settings of a container that other projects use too, once a person
//! agreed to change it for all of them.

use crate::share::{Hidden, asks, differs};
use doze_config::{Config, Differs};
use doze_control::ShareAnswer;
use std::fmt;
use std::path::{Path, PathBuf};

/// Why a stack cannot have a shared container as its doze.hcl asks for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Other projects use it with other settings.
    Differs {
        /// The block, as a person names it: `container "db"`.
        block: String,
        /// The shared container's name.
        name: String,
        differs: Differs,
    },
    /// It cannot be had now.
    NotAvailable { block: String, why: String },
}

impl Refusal {
    /// What to do about it; empty when the sentence says all there is.
    #[must_use]
    pub fn fix(&self) -> String {
        match self {
            Refusal::Differs { differs, .. } => differs.fix(),
            Refusal::NotAvailable { .. } => String::new(),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Differs {
                block,
                name,
                differs,
            } => write!(f, "{block}: {}", differs.sentence(name)),
            Refusal::NotAvailable { block, why } => write!(f, "{block}: {why}"),
        }
    }
}

/// Why `cfg` (read without asking anybody) would not get one of its shared containers; `None` when it has none, or can have
/// them all. It changes nothing and wakes no container. The daemon for the shared containers of the doze home `home` is
/// started, as `exe` (doze `version`), only when it left a record: without one there is nothing to be refused for. A
/// project's own `home` has no part in it: there is one such daemon for all of them.
#[must_use]
pub fn refused(cfg: &Config, home: &Path, exe: PathBuf, version: &str) -> Option<Refusal> {
    let hidden = Hidden::of(home, exe, version);
    if !hidden.has_a_say() {
        return None;
    }
    joined(cfg, &hidden, false).err()
}

/// Asks for every shared container of `cfg` with its settings as they are now, for every project that uses it.
///
/// # Errors
/// One cannot be had.
pub fn change(cfg: &Config, home: &Path, exe: PathBuf, version: &str) -> Result<(), Refusal> {
    joined(cfg, &Hidden::of(home, exe, version), true)
}

fn joined(cfg: &Config, hidden: &Hidden, change: bool) -> Result<(), Refusal> {
    let not_available = |block: &str, why| Refusal::NotAvailable {
        block: block.to_owned(),
        why,
    };
    for (block, mut ask) in asks(cfg).map_err(|why| not_available("doze.hcl", why))? {
        (ask.change, ask.check) = (change, !change);
        match hidden.join(&ask) {
            Ok(ShareAnswer::Given(_)) => {}
            Ok(ShareAnswer::Differs(d, _)) => {
                return Err(Refusal::Differs {
                    block,
                    name: ask.name,
                    differs: differs(&d),
                });
            }
            Err(why) => return Err(not_available(&block, why)),
        }
    }
    Ok(())
}
