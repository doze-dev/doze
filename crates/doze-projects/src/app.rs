//! Where the desktop app says that it holds a doze home: a lock for as long as it runs, and the socket a second launch
//! hands its arguments to.

use std::path::{Path, PathBuf};

/// The app's folder in the doze home.
pub const DIR: &str = "desk";

/// The lock an app holds while it runs.
#[must_use]
pub fn lock(home: &Path) -> PathBuf {
    home.join(DIR).join("app.lock")
}

/// The socket it listens on.
#[must_use]
pub fn socket(home: &Path) -> PathBuf {
    home.join(DIR).join("app.sock")
}
