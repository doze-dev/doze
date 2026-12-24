//! Whether a stack can have the parts of shared containers its doze.hcl asks for: what the file alone says
//! ([`misread`]), and what doze's daemon for shared containers says ([`refused`]). `doze up` asks both before it stops
//! the daemon that runs the stack now: the new one would ask the same as it reads doze.hcl, and be refused with the
//! stack down.

use crate::share::Joins;
use doze_config::{Config, SharedImage};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// What is wrong with the image of one of `cfg`'s shared containers, the first one, named. Asks nobody.
#[must_use]
pub fn misread(cfg: &Config) -> Option<String> {
    let used = cfg.instances.iter().filter(|i| i.enabled);
    used.filter_map(|i| Some((i, SharedImage::read(i.uses()?).err()?)))
        .map(|(i, why)| format!("{}: {why}", i.title()))
        .next()
}

/// Why `cfg` (read without asking anybody) would not start for one of its shared containers, the block named; `None`
/// when it has none, or can have them all. It starts doze's daemon for shared containers, as `exe` (doze `version`), when that
/// does not run, and wakes no container.
#[must_use]
pub fn refused(cfg: &Config, exe: PathBuf, version: &str) -> Option<String> {
    if !cfg
        .instances
        .iter()
        .any(|i| i.enabled && i.uses().is_some())
    {
        return None;
    }
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), cfg.home.clone())]);
    let asked = Joins::new(&env, exe, version).and_then(|joins| joins.all_of(cfg));
    asked.err()
}
