//! The engine's daemon in an engine set: its file's name, and where it is in a set of either name.
//!
//! Std only: `xtask` compiles this file too, so that the bundle is made by the same names.

use std::path::{Path, PathBuf};

/// The daemon's file name in an engine set.
pub const DAEMON: &str = "doze-containerd";
/// Its name in the sets up to engine 0.1.10, which stay installable, and to go back to. A program from then asks for it
/// by this name in whatever copy is installed.
pub const DAEMON_BEFORE: &str = "doze-containersd";

/// The daemon in the engine set `set`, by the name that set has it under. With none there, where one would be.
#[must_use]
pub fn daemon_in(set: &Path) -> PathBuf {
    [DAEMON, DAEMON_BEFORE]
        .iter()
        .map(|name| set.join(name))
        .find(|path| path.is_file())
        .unwrap_or_else(|| set.join(DAEMON))
}
