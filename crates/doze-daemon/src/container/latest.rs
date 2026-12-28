//! What two state folders of one stack note of its containers. The containers are there once, called after the stack; each
//! folder notes what it knew when the stack last ran from it. When one takes the place of the other
//! (`doze up --take-data`), the notes of the later run stay: the earlier ones speak of a container that is gone.

use super::{first_start, kept, last};
use std::path::Path;
use std::time::SystemTime;

/// Of each block, the notes in the state folder `other` that are later than those in `into` take their place. Volumes that
/// wait to be mounted again are kept from both.
///
/// # Errors
/// One could not be read or written.
pub fn keep(other: &Path, into: &Path) -> Result<(), String> {
    let blocks = match std::fs::read_dir(other.join("clusters")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        blocks => blocks.map_err(|e| format!("{}: {e}", other.display()))?,
    };
    for block in blocks.flatten() {
        let (from, to) = (block.path(), into.join("clusters").join(block.file_name()));
        if !from.is_dir() || of_others(&from, &to) {
            continue;
        }
        for name in [last::FILE, first_start::FILE] {
            let (new, old) = (from.join(name), to.join(name));
            if written(&new) > written(&old) {
                copy(&new, &old).map_err(|e| format!("{}: {e}", old.display()))?;
            }
        }
        kept::join(&to, &from)?;
    }
    Ok(())
}

/// The notes name two containers: neither is later than the other.
fn of_others(a: &Path, b: &Path) -> bool {
    let of = |dir| last::read(dir).ok().flatten().map(|l| l.container);
    let named = [of(a), of(b)].map(|c| c.filter(|c| !c.is_empty()));
    matches!(named, [Some(a), Some(b)] if a != b)
}

/// `None`, which is before any: it is not there.
fn written(file: &Path) -> Option<SystemTime> {
    std::fs::metadata(file).and_then(|m| m.modified()).ok()
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    let text = std::fs::read(from)?;
    if let Some(dir) = to.parent() {
        doze_os::fs::create_private(dir)?;
    }
    doze_fs::fs::write_durably_private(&doze_fs::fs::RealFs, to, &text)
}

#[cfg(test)]
#[path = "latest_tests.rs"]
mod tests;
