//! The shared stack: the one stack whose containers every project on the machine can use. It is an ordinary project
//! in a folder of the doze home, and the only one that may have its name. This is the one place that knows the name
//! and the folder.

use crate::StackKey;
use std::path::{Path, PathBuf};

/// The shared stack's name, which is its folder's name too.
pub const NAME: &str = "shared";

/// The shared stack's project folder under the doze home `home` (not made here).
pub fn dir(home: &Path) -> PathBuf {
    home.join(NAME)
}

/// Whether `project` (a folder) is the shared stack's: the same folder on disk, through links and however it is
/// spelled. A shared stack that has no folder yet is no project's.
pub fn is(home: &Path, project: &Path) -> bool {
    match (std::fs::canonicalize(dir(home)), project.canonicalize()) {
        (Ok(shared), Ok(project)) => shared == project,
        _ => false,
    }
}

/// What stands for a doze.hcl of doze's own daemon for the containers projects share, under the doze home `home`: it is
/// started with this path as any stack's daemon is with its file. There is no such file, and one that is there is not
/// read.
#[must_use]
pub fn config(home: &Path) -> PathBuf {
    home.join(NAME).join("doze.hcl")
}

/// Where that daemon keeps its record, its log and its control socket, as any stack's does.
#[must_use]
pub fn key(home: &Path) -> StackKey {
    StackKey::for_config(home, &config(home))
}

/// Whether a daemon started with `path` is that one.
#[must_use]
pub fn is_config(home: &Path, path: &Path) -> bool {
    path == config(home)
}
