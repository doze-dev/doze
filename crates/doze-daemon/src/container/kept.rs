//! The unnamed volumes of a container that is made again: an image's `VOLUME` that the block names no volume for. The
//! engine would give the new container empty ones and leave the old ones to nobody, and for many a database that is all
//! its data. So the new one mounts them where the old one did, as Compose does.
//!
//! Only the old container says which they are, and it has to go before the new one can have its name. So they are written
//! down beside the block's data before it goes, until the new one is made. A reset reads that too, and deletes them.

use super::request::Want;
use doze_containers_proto::control::{ContainerView, VolumeView};
use doze_runspec::Mount;
use std::path::Path;

/// The file, in the block's state folder.
pub(crate) const FILE: &str = "kept-volumes.json";

/// The mounts of `old` that the new container of `want` takes over: the unnamed volumes that `all` still has, but for
/// those where the block mounts something itself now.
pub(super) fn of(old: &ContainerView, all: &[VolumeView], want: &Want) -> Vec<Mount> {
    let mounts = old.request.mounts.iter();
    let free = |m: &&Mount| {
        let at = |m: &Mount| m.target().trim_end_matches('/').to_owned();
        !want.request.mounts.iter().any(|w| at(w) == at(m))
    };
    mounts
        .filter(|m| unnamed(m, all))
        .filter(free)
        .cloned()
        .collect()
}

/// Those written down in `dir` that `all` still has; none when nothing is written.
///
/// # Errors
/// What is written cannot be read: whose data would be left behind is not known.
pub(super) fn read(dir: &Path, all: &[VolumeView]) -> Result<Vec<Mount>, String> {
    let kept = written(dir)?;
    Ok(kept.into_iter().filter(|m| unnamed(m, all)).collect())
}

/// The names of those written down in `dir`.
///
/// # Errors
/// As [`read`]'s.
pub(super) fn names(dir: &Path) -> Result<Vec<String>, String> {
    Ok(named(&written(dir)?).map(str::to_owned).collect())
}

/// Writes them down in `dir`, on the disk once this answers.
pub(super) fn write(dir: &Path, kept: &[Mount]) -> Result<(), String> {
    if kept.is_empty() {
        return forget(dir);
    }
    let file = dir.join(FILE);
    let write = || {
        std::fs::create_dir_all(dir)?;
        let text = serde_json::to_vec(kept)?;
        doze_fs::fs::write_durably_private(&doze_fs::fs::RealFs, &file, &text)
    };
    write().map_err(|e| format!("{} could not be written first ({e})", file.display()))
}

/// The container that has them is made: it says itself which they are.
pub(super) fn forget(dir: &Path) -> Result<(), String> {
    let file = dir.join(FILE);
    match std::fs::remove_file(&file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{}: {e}", file.display()))
        }
        _ => Ok(()),
    }
}

/// The name of each volume that `mounts` mounts.
pub(super) fn named(mounts: &[Mount]) -> impl Iterator<Item = &str> {
    mounts.iter().filter_map(|m| match m {
        Mount::Volume { name, .. } => name.as_deref(),
        _ => None,
    })
}

fn unnamed(m: &Mount, all: &[VolumeView]) -> bool {
    let Mount::Volume { name: Some(n), .. } = m else {
        return false;
    };
    all.iter().any(|v| v.anonymous && v.name == *n)
}

fn written(dir: &Path) -> Result<Vec<Mount>, String> {
    let file = dir.join(FILE);
    let text = match std::fs::read(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        text => text.map_err(|e| format!("{}: {e}", file.display()))?,
    };
    serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", file.display()))
}
