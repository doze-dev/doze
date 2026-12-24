//! Whether a stack can have the parts of shared containers its doze.hcl asks for, as doze's daemon for them says. `doze up`
//! asks before it stops the daemon that runs the stack now: the new one would ask the same as it reads doze.hcl, and be
//! refused with the stack down.

use crate::share::Joins;
use doze_config::Config;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Why `cfg` (read without asking anybody) would not start for one of its shared containers, the block named; `None`
/// when it has none, or can have them all. It starts doze's daemon for shared containers, as `exe` (doze `version`), when that
/// does not run, and wakes no container.
#[must_use]
pub fn refused(cfg: &Config, exe: PathBuf, version: &str) -> Option<String> {
    if !cfg
        .instances
        .iter()
        .any(|i| i.enabled && i.shared().is_some())
    {
        return None;
    }
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), cfg.home.clone())]);
    let asked = Joins::new(&env, exe, version).and_then(|joins| joins.all_of(cfg));
    asked.err()
}
