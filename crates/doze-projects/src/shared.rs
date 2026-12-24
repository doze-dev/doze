//! The name no project's stack may have: the containers that projects share have their addresses under it
//! (`postgres-18.shared.doze`). This is the one place that knows it.

use crate::StackKey;
use std::path::{Path, PathBuf};

/// `shared`.
pub const NAME: &str = "shared";

/// What stands for a doze.hcl of doze's own daemon for the containers projects share, under the doze home `home`: it is
/// started with this path as any stack's daemon is with its file. There is no such file, and one that is there is not
/// read.
#[must_use]
pub fn config(home: &Path) -> PathBuf {
    home.join(NAME).join("doze.hcl")
}

/// The file that keeps that daemon's containers off `.doze` names, on 127.0.0.1 alone. What is in it is not read.
///
/// It is for tests and proofs only: they must not reach the machine's own names service. No command of doze writes it, and
/// it is no setting. Names are on otherwise, whatever the environment of the project that starts the daemon says.
#[must_use]
pub fn names_off(home: &Path) -> PathBuf {
    home.join(NAME).join("names-off")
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
