//! A stack's setup as written (the stack page's Setup tab): the config files a load reads, each read as it is on disk
//! and painted for the eye, line by line, with the instance blocks it declares. No GPUI here: the app draws the lines.
//!
//! The colours come from doze-hcl's scanner (Go's HCL tokens), so a heredoc, a nested `${…}` and every kind of comment
//! read as the loader reads them; it never fails, and where it gives up on a broken file (the rest of the file as one
//! invalid token) a small line lexer paints what is left. This does not load or check the file: whether it loads is
//! the CLI's to say, and its words are shown beside these lines.
#![allow(clippy::disallowed_methods, reason = "the app runs it with `aside`")]

mod files;
mod lines;
mod paint;
#[cfg(test)]
mod tests;

pub use files::{DOTENV, Stamp, calls_env, config_files, stamp};
pub use paint::{Header, Ink, Line, paint};

use std::path::{Path, PathBuf};

/// The most of one file read: past this it is cut, and says so.
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// One config file, painted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SetupFile {
    /// Its name in the folder: `doze.hcl`, `db.doze.hcl`.
    pub name: String,
    pub path: PathBuf,
    /// The file as it is on disk (what Copy copies).
    pub text: String,
    pub lines: Vec<Line>,
    /// The instance blocks it declares, by line.
    pub headers: Vec<Header>,
    /// It was cut at [`MAX_BYTES`].
    pub cut: bool,
    /// It could not be read: the reason.
    pub unread: Option<String>,
}

impl SetupFile {
    /// The line (0-based) with the most characters: the one the view is as wide as.
    #[must_use]
    pub fn widest(&self) -> usize {
        self.lines
            .iter()
            .enumerate()
            .max_by_key(|(_, l)| l.text.chars().count())
            .map_or(0, |(i, _)| i)
    }
}

/// A stack's config files, painted, and the stamp they were read at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Setup {
    pub files: Vec<SetupFile>,
    pub stamp: Stamp,
}

/// Reads the stack in `dir`'s config files, as a load would gather them, and paints each.
#[must_use]
pub fn read(dir: &Path) -> Setup {
    let stamp = stamp(dir);
    let files = config_files(dir).iter().map(|p| read_file(p)).collect();
    Setup { files, stamp }
}

/// One file, read (at most [`MAX_BYTES`]) and painted.
#[must_use]
pub fn read_file(path: &Path) -> SetupFile {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut f = SetupFile {
        name,
        path: path.to_path_buf(),
        ..SetupFile::default()
    };
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            f.unread = Some(e.to_string());
            return f;
        }
    };
    let max = usize::try_from(MAX_BYTES).unwrap_or(usize::MAX);
    f.cut = bytes.len() > max;
    let text = String::from_utf8_lossy(bytes.get(..max).unwrap_or(&bytes)).into_owned();
    (f.lines, f.headers) = paint(&text);
    f.text = text;
    f
}
