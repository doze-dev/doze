//! The shared containers as the record has them, before this daemon has one of them. It brings them in just before it answers
//! (`host.rs`). What a daemon before it that was killed left running is stopped earlier, and a first start among that is
//! waited for (`entry_running.rs`), so it has to be known there.

use super::store::{Shared, Store};
use crate::container::ContainerPlanner;
use doze_config::Config;
use doze_fs::fs::RealFs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Each container on the record in the state folder `dir`, by the engine of `cfg`, the stack of the shared containers; to look
/// at, not to run. It blocks, and writes nothing. One that cannot be read is left out: [`super::begin`] says why.
pub(crate) fn of_record(cfg: &Config, dir: &Path) -> Vec<Arc<ContainerPlanner>> {
    let Ok(users) = Store::open(RealFs, dir).users() else {
        return Vec::new();
    };
    let of = |(name, s): (&String, &Shared)| {
        let i = s.settings.read().ok()?.instance(name).ok()?;
        ContainerPlanner::new(cfg, &i, PathBuf::new()).map(Arc::new)
    };
    users.iter().filter_map(of).collect()
}
