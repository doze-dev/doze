//! Folders in the doze home that are a project's own: its source, with the doze.hcl or files of that kind by other names, or
//! the folder where a doze.hcl keeps the data (`data_dir`). Doze did not choose the place, so they stay whole, like the ones
//! elsewhere on the computer.

use super::files::{is_link, names_in};
use super::layout::is_project;
use std::path::Path;

/// Whether `dir` has a project's file: doze reads every one that ends so.
pub(super) fn is_source(dir: &Path) -> bool {
    let mut all = names_in(dir).into_iter();
    all.any(|at| at.extension().is_some_and(|x| x == "hcl") && !at.is_dir())
}

/// Whether `at`, something in the doze home `home` that is not doze's, is a project's: such a folder, one that has one in it,
/// or what is beside a project's file. The home may be a source itself.
pub(super) fn is_ones(home: &Path, at: &Path) -> bool {
    let up = at
        .ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(home));
    holds_one(at) || up.into_iter().any(is_source)
}

/// Whether `at` is such a folder, or has one in it.
fn holds_one(at: &Path) -> bool {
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
