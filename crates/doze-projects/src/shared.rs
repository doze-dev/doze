//! The shared stack: the one stack whose containers every project on the machine can use. It is an ordinary project
//! in a folder of the doze home, and the only one that may have its name. This is the one place that knows the name
//! and the folder. A person is never shown it as a stack ([`key`] is what the lists leave out).

use crate::StackKey;
use std::path::{Path, PathBuf};

/// The shared stack's name, which is its folder's name too.
pub const NAME: &str = "shared";

/// The shared stack's project folder under the doze home `home` (not made here).
pub fn dir(home: &Path) -> PathBuf {
    home.join(NAME)
}

/// Its key under `home`: whose control socket and record are the shared containers', and no project's.
pub fn key(home: &Path) -> StackKey {
    StackKey::for_config(home, &dir(home).join("doze.hcl"))
}

/// Whether `project` (a folder) is the shared stack's: the same folder on disk, through links and however it is
/// spelled. A shared stack that has no folder yet is no project's.
pub fn is(home: &Path, project: &Path) -> bool {
    match (std::fs::canonicalize(dir(home)), project.canonicalize()) {
        (Ok(shared), Ok(project)) => shared == project,
        _ => false,
    }
}
