//! The unnamed volumes of a container that is made again: an image's `VOLUME` that the block names no volume for. The
//! engine would give the new container empty ones and leave the old ones to nobody, and for many a database that is all
//! its data. So the new one mounts them where the old one did, as Compose does.
//!
//! Only the old container says which they are, and it has to go before the new one can have its name. So they are written
//! down beside the block's data before it goes, until a container mounts them. One in whose place the block mounts
//! something itself now stays on the note: with the old settings back it is mounted again. A container that is deleted
//! leaves its own there for the next one. A reset reads the note too, and deletes them.

use super::request::Want;
use doze_containers_proto::control::{ContainerView, VolumeView};
use doze_runspec::Mount;
use std::path::Path;

/// The file, in the block's state folder.
pub(crate) const FILE: &str = "kept-volumes.json";

/// Where it is in the container.
pub(super) fn at(m: &Mount) -> &str {
    m.target().trim_end_matches('/')
}

/// Whether the block mounts nothing itself where `m` is.
pub(super) fn is_free(m: &Mount, want: &Want) -> bool {
    !want.request.mounts.iter().any(|w| at(w) == at(m))
}

/// Every unnamed volume of the block that `all` still has: those of its container `old`, then those written down in `dir`.
///
/// # Errors
/// What is written cannot be read: whose data would be left behind is not known.
pub(super) fn known(
    dir: &Path,
    old: Option<&ContainerView>,
    all: &[VolumeView],
) -> Result<Vec<Mount>, String> {
    let its = old.into_iter().flat_map(|v| v.request.mounts.clone());
    let mut out: Vec<Mount> = Vec::new();
    for m in its.chain(written(dir)?) {
        if unnamed(&m, all) && !mounted(&m, &out) {
            out.push(m);
        }
    }
    Ok(out)
}

/// Of the `known`, what the new container of `want` takes over: the first for each place where the block mounts nothing
/// itself; and those that stay on the note.
pub(super) fn taken(known: Vec<Mount>, want: &Want) -> (Vec<Mount>, Vec<Mount>) {
    let mut places = std::collections::BTreeSet::new();
    known
        .into_iter()
        .partition(|m| is_free(m, want) && places.insert(at(m).to_owned()))
}

/// The container `v` is there, and says itself which it mounts. A note that does not read may name others that hold data: it
/// is set aside, and said.
pub(super) fn settle(dir: &Path, v: &ContainerView) -> Result<(), String> {
    let Ok(mut noted) = written(dir) else {
        return set_aside(&dir.join(FILE));
    };
    let had = noted.len();
    noted.retain(|m| !mounted(m, &v.request.mounts));
    if noted.len() == had {
        return Ok(());
    }
    write(dir, &noted)
}

/// Moves the note `file`, which does not read, out of the way of the next one, for a person to look at.
pub(super) fn set_aside(file: &Path) -> Result<(), String> {
    let note = file.file_name().unwrap_or_default().to_string_lossy();
    let name = |n: u32| match n {
        1 => file.with_file_name(format!("{note}.bad")),
        n => file.with_file_name(format!("{note}.bad-{n}")),
    };
    let free = (1..=99).map(name).find(|to| !to.exists());
    let to = free.unwrap_or_else(|| name(100));
    std::fs::rename(file, &to).map_err(|e| format!("{}: {e}", file.display()))?;
    crate::say::say(format_args!(
        "{} does not read, and may name volumes with data in them: it is kept as {}",
        file.display(),
        to.display()
    ));
    Ok(())
}

/// Whether the volume of `m` is one of `all`.
fn mounted(m: &Mount, all: &[Mount]) -> bool {
    named(std::slice::from_ref(m)).any(|n| named(all).any(|o| o == n))
}

/// The names of those written down in `dir`.
///
/// # Errors
/// As [`known`]'s.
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
        doze_os::fs::create_private(dir)?;
        let text = serde_json::to_vec(kept)?;
        doze_fs::fs::write_durably_private(&doze_fs::fs::RealFs, &file, &text)
    };
    write().map_err(|e| format!("{} could not be written first ({e})", file.display()))
}

fn forget(dir: &Path) -> Result<(), String> {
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

pub(super) fn unnamed(m: &Mount, all: &[VolumeView]) -> bool {
    let Mount::Volume { name: Some(n), .. } = m else {
        return false;
    };
    all.iter().any(|v| v.anonymous && v.name == *n)
}

/// Those written down in `dir`, whether they are there or not.
///
/// # Errors
/// As [`known`]'s.
pub(super) fn noted(dir: &Path) -> Result<Vec<Mount>, String> {
    written(dir)
}

fn written(dir: &Path) -> Result<Vec<Mount>, String> {
    let file = dir.join(FILE);
    let text = match std::fs::read(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        text => text.map_err(|e| format!("{}: {e}", file.display()))?,
    };
    serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", file.display()))
}
