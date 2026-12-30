//! Being told by the system that something under some folders changed, without looking and without a timer: FSEvents on
//! macOS (one stream for all the folders, with everything under them, and no open file for any), inotify on Linux (one
//! watch for each folder).
//!
//! What is told is a reason to look and no more: it may come twice, late, or for a change that was undone. Whoever is
//! told compares what is there with what they saw before. A file that is written is told when it is closed.
//!
//! [`Notice::cover`] fails where the system tells nothing or not all: on a network's or a virtual machine's shared
//! folder, where changes made on the other side never arrive, when Linux has no watches left, and on Windows, where
//! this is not built. The caller then has to look by itself.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod nothing;
#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(target_os = "macos")]
use macos as imp;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
use nothing as imp;

/// What was told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told<'a> {
    /// Something happened to the file at this path.
    File(&'a Path),
    /// Something happened to the folder at this path: it was made, renamed or removed, with all that is in it.
    Folder(&'a Path),
    /// Some of it was lost, or happened too fast to be listed: anything may have changed.
    Anything,
}

/// Who is told, on a thread of the system's or of the runtime's: it must not block, and must not panic.
pub type Tell = Arc<dyn Fn(Told<'_>) + Send + Sync>;

/// Folders that are watched until this is dropped.
#[derive(Debug)]
pub struct Notice {
    imp: imp::Notice,
}

impl Notice {
    /// Watches nothing yet. On Linux it needs the runtime, whose task reads what the kernel says.
    ///
    /// # Errors
    /// The system does not tell.
    pub fn new(tell: Tell) -> io::Result<Notice> {
        Ok(Notice {
            imp: imp::Notice::new(tell)?,
        })
    }

    /// Watches from now on `tops`, and nothing that was watched before and is not in it. `under` are the folders in
    /// them that matter, for a system that watches each folder by itself; the other watches all that is under a top. All
    /// are real paths ([`std::fs::canonicalize`]), as the paths told are. A folder that is not there is left out.
    ///
    /// Whether something is watched that was not: a change made to it before this came back may never be told, so the
    /// caller looks once more.
    ///
    /// # Errors
    /// Not all of it can be watched. What is watched then is not known.
    pub fn cover(&mut self, tops: &[PathBuf], under: &[PathBuf]) -> io::Result<bool> {
        if let Some(far) = tops.iter().find(|t| imp::untold(t)) {
            return Err(io::Error::other(format!(
                "the disk of {} does not say what changes on it",
                far.display()
            )));
        }
        self.imp.cover(tops, under)
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests;
