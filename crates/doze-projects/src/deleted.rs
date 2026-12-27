//! A state folder that is being deleted. It gets another name first, one no stack's folder can have, so that its own is free
//! at once: a stack that starts meanwhile makes a folder of its own, whole. Whoever finds one under such a name finds what
//! a deletion that was cut short has left.

use std::path::{Path, PathBuf};

/// What follows the slug in its name; a slug has no dot in it.
pub(crate) const DELETED: &str = ".deleted-";

/// The name that `dir` gets for its deletion, next to it; `None` when it has no name, or no such name is free.
#[must_use]
pub fn name_for(dir: &Path) -> Option<PathBuf> {
    let name = dir.file_name()?.to_str()?;
    let free = |p: &PathBuf| {
        std::fs::symlink_metadata(p).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    };
    (1..1000)
        .map(|n| dir.with_file_name(format!("{name}{DELETED}{n}")))
        .find(free)
}

/// Whether `dir` is what a deletion that was cut short has left.
#[must_use]
pub fn is_remnant(dir: &Path) -> bool {
    let name = dir.file_name().map(|n| n.to_string_lossy());
    name.is_some_and(|n| n.contains(DELETED))
}
