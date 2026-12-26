//! What is there and could not be read. Which certificates are in use is asked of files, and one that cannot be read says
//! nothing: taken for an empty one, it would have a certificate that is in use removed as a leftover.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// A file that is there, and could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread {
    /// What it holds, in a person's words.
    what: &'static str,
    path: PathBuf,
    why: String,
}

impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let path = doze_os::fs::shown(&self.path);
        write!(f, "{}, {path}, could not be read: {}", self.what, self.why)
    }
}

impl std::error::Error for Unread {}

/// What is in the file at `path`; `None` when there is no such file.
///
/// # Errors
/// Anything else: what is in it is not known.
pub(crate) fn read(what: &'static str, path: &Path) -> Result<Option<Vec<u8>>, Unread> {
    match std::fs::read(path) {
        Ok(all) => Ok(Some(all)),
        // The second when what should be its folder is a file.
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(None),
        Err(e) => Err(Unread {
            what,
            path: path.to_path_buf(),
            why: e.to_string(),
        }),
    }
}
