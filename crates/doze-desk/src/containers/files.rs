//! A container's Files tab, without the UI: what a listing and a preview show, the path bar's parts, and a save to
//! Downloads. The engine reads the container's own files (`container.files`, `container.read`), so a minimal image
//! with no shell is browsed like any other; the tab is view-only (nothing is edited, uploaded, deleted or renamed).
//! Looking never wakes anything: while the VM sleeps the tab says so and offers Wake, which wakes the VM only.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use doze_containers_client::Fault;
use doze_containers_client::control::FileChunk;
pub use doze_containers_client::control::{DirEntry, DirListing, EntryKind, VmPhase};
use doze_containers_client::files::{asleep, unknown_op};
use doze_containers_view::files::NoText;

#[path = "files_fixture.rs"]
pub mod fixture;

/// The most of a file a preview reads and shows.
pub const PREVIEW_MOST: u32 = 256 * 1024;

/// What a folder's pane shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listed {
    /// Its entries.
    Shown(DirListing),
    /// The VM sleeps: Wake offered.
    Asleep,
    /// The engine was built before these ops.
    TooOld,
    /// Anything else, in the engine's words.
    Failed(String),
}

/// What a file's preview shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preview {
    /// Its text.
    Text(String),
    /// Why there is no text.
    NoText(NoText),
    /// The VM sleeps.
    Asleep,
    /// The engine was built before these ops.
    TooOld,
    /// Anything else, in the engine's words.
    Failed(String),
}

fn refused<T>(f: &Fault, asleep_: T, too_old: T, failed: impl FnOnce(String) -> T) -> T {
    if asleep(f) {
        asleep_
    } else if unknown_op(f) {
        too_old
    } else {
        failed(f.message.clone())
    }
}

/// A listing's answer, as shown.
#[must_use]
pub fn listed(answer: Result<DirListing, Fault>) -> Listed {
    match answer {
        Ok(l) => Listed::Shown(l),
        Err(f) => refused(&f, Listed::Asleep, Listed::TooOld, Listed::Failed),
    }
}

/// A preview read's answer (the first [`PREVIEW_MOST`] bytes), as shown: text only when the whole file was read,
/// holds no NUL and is UTF-8.
#[must_use]
pub fn previewed(answer: Result<FileChunk, Fault>) -> Preview {
    let chunk = match answer {
        Ok(c) => c,
        Err(f) if f.code == doze_containers_client::ErrorCode::Invalid && !unknown_op(&f) => {
            return Preview::NoText(NoText::NotAFile);
        }
        Err(f) => return refused(&f, Preview::Asleep, Preview::TooOld, Preview::Failed),
    };
    if chunk.size > u64::from(PREVIEW_MOST) || !chunk.at_end() {
        return Preview::NoText(NoText::TooBig(chunk.size));
    }
    if chunk.bytes.is_empty() {
        return Preview::NoText(NoText::Empty);
    }
    if chunk.bytes.contains(&0) {
        return Preview::NoText(NoText::Binary);
    }
    match String::from_utf8(chunk.bytes) {
        Ok(text) => Preview::Text(text),
        Err(_) => Preview::NoText(NoText::Binary),
    }
}

/// One part of the path bar: what it says and the folder it opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crumb {
    /// Its word: the container's name for the root, else the folder's name.
    pub label: String,
    /// The folder, absolute.
    pub path: String,
}

/// The path bar of `path` (absolute) in `container`: the root, then each folder down to it.
#[must_use]
pub fn crumbs(container: &str, path: &str) -> Vec<Crumb> {
    let mut out = vec![Crumb {
        label: container.to_owned(),
        path: "/".to_owned(),
    }];
    let mut at = String::new();
    for part in path.split('/').filter(|p| !p.is_empty()) {
        at.push('/');
        at.push_str(part);
        out.push(Crumb {
            label: part.to_owned(),
            path: at.clone(),
        });
    }
    out
}

/// The path of `name` in the folder `dir`.
#[must_use]
pub fn child(dir: &str, name: &str) -> String {
    format!("{}/{name}", dir.trim_end_matches('/'))
}

/// The last part of a path: what a saved copy is called.
#[must_use]
pub fn base(path: &str) -> &str {
    path.rsplit('/')
        .find(|p| !p.is_empty() && *p != "." && *p != "..")
        .unwrap_or("file")
}

/// `name`, then `name (2)`, `name (3)`, …, the number before the extension (`app (2).log`).
fn candidate(name: &str, n: u32) -> String {
    if n < 2 {
        return name.to_owned();
    }
    match name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()) {
        Some((stem, ext)) => format!("{stem} ({n}).{ext}"),
        None => format!("{name} ({n})"),
    }
}

/// A new file in `dir` for `name`, never over one that is there.
fn create_new(dir: &Path, name: &str) -> Result<(PathBuf, std::fs::File), String> {
    for n in 1..1000 {
        let path = dir.join(candidate(name, n));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(f) => return Ok((path, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    Err(format!("{} holds too many copies of {name}", dir.display()))
}

/// Saves the file whose parts `read(offset)` gives into `dir` under its own name (a number added when that is
/// taken), part by part. A file that changes between parts (size or time) is not saved: the partial copy goes.
/// Returns the saved copy's name and size.
///
/// # Errors
/// The engine's refusal, the file changing, or the folder refusing the copy; nothing is left behind.
pub fn save(
    dir: &Path,
    name: &str,
    mut read: impl FnMut(u64) -> Result<FileChunk, Fault>,
) -> Result<(String, u64), String> {
    let first = read(0).map_err(|f| f.message)?;
    let (path, mut file) = create_new(dir, name)?;
    let written = (|| {
        let mut chunk = first.clone();
        let mut at = 0u64;
        loop {
            if (chunk.size, chunk.mtime_secs, chunk.mtime_nanos)
                != (first.size, first.mtime_secs, first.mtime_nanos)
            {
                return Err(doze_containers_view::files::CHANGED.to_owned());
            }
            file.write_all(&chunk.bytes).map_err(|e| e.to_string())?;
            at += chunk.bytes.len() as u64;
            if chunk.bytes.is_empty() || at >= first.size {
                return Ok(at);
            }
            chunk = read(at).map_err(|f| f.message)?;
        }
    })();
    match written.and_then(|n| file.sync_all().map(|()| n).map_err(|e| e.to_string())) {
        Ok(n) => {
            let shown = path
                .file_name()
                .map_or_else(|| name.to_owned(), |f| f.to_string_lossy().into_owned());
            Ok((shown, n))
        }
        Err(why) => {
            let _ = std::fs::remove_file(&path);
            Err(why)
        }
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
