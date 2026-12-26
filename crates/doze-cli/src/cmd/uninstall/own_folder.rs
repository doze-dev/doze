//! Folders in the doze home that are a project's own: its source, with the doze.hcl, or the folder where a doze.hcl keeps the
//! data (`data_dir`). Doze did not choose the place, so they stay whole, like the ones elsewhere on the computer.

use super::files::{is_link, names_in};
use super::layout::is_project;
use std::path::Path;

/// Whether `dir` has a project's file.
pub(super) fn is_source(dir: &Path) -> bool {
    dir.join("doze.hcl").is_file()
}

/// Whether `at` is such a folder, or has one in it.
pub(super) fn holds_one(at: &Path) -> bool {
    let mut dirs = vec![at.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        if is_link(&dir) || !dir.is_dir() {
            continue;
        }
        if is_source(&dir) || is_project(&dir) {
            return true;
        }
        dirs.extend(names_in(&dir));
    }
    false
}
