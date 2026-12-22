//! What a container's Files tab says: its table's figures, why a folder or a file cannot be shown, and what a
//! save did. The tab is view-only: it lists, previews and saves a copy, and says so; it edits, uploads, deletes and
//! renames nothing.

use doze_containers_proto::files::{DirEntry, DirListing, EntryKind, FileChunk};

use crate::Invocation;
use crate::format::{ago, bytes, count};

/// What the tab says of itself, under its path bar.
pub const VIEW_ONLY: &str = "read straight from the container's files: nothing here changes them";

/// The size column of an entry: a file's size, `—` for a folder (its size says nothing), and a link's target.
#[must_use]
pub fn size(e: &DirEntry) -> String {
    match e.kind {
        EntryKind::Dir => "—".to_owned(),
        EntryKind::Link if e.opens() => "—".to_owned(),
        EntryKind::File => bytes(e.size),
        EntryKind::Link | EntryKind::Other => String::new(),
    }
}

/// The modified column: `3 hours ago`, from milliseconds since the epoch now; nothing for a time before 1971
/// (an image's files are often stamped 0, which says nothing).
#[must_use]
pub fn modified(e: &DirEntry, now_ms: u64) -> String {
    let at = u64::try_from(e.mtime_secs)
        .unwrap_or(0)
        .saturating_mul(1000);
    if at < 365 * 86_400_000 {
        return String::new();
    }
    ago(now_ms.saturating_sub(at))
}

/// What a link says after its name: `→ usr/lib`.
#[must_use]
pub fn link(e: &DirEntry) -> Option<String> {
    e.link.as_ref().map(|to| format!("→ {to}"))
}

/// What the table says under its last row when the folder holds more than it shows.
#[must_use]
pub fn more(l: &DirListing) -> Option<String> {
    l.more().then(|| {
        format!(
            "showing the first {} of {}",
            l.entries.len(),
            count(
                usize::try_from(l.total).unwrap_or(usize::MAX),
                "entry",
                "entries"
            )
        )
    })
}

/// An empty folder.
pub const EMPTY: &str = "This folder is empty.";

/// While the VM sleeps: nothing is woken just to look.
#[must_use]
pub fn asleep(name: &str) -> (String, String) {
    (
        format!("Containers is asleep: wake it to browse the files of {name}."),
        format!("Looking never wakes it. Wake starts the engine only: {name} stays as it is."),
    )
}

/// The engine was built before the Files tab, with the step that updates it.
#[must_use]
pub fn too_old(inv: Invocation) -> (String, String) {
    (
        "This engine is too old to show a container's files.".to_owned(),
        format!(
            "Update it with {}, then open this tab again.",
            inv.cmd("install")
        ),
    )
}

/// The preview of a file: why it shows no text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoText {
    /// Its bytes are not text.
    Binary,
    /// It is larger than the preview reads.
    TooBig(u64),
    /// It is a link that leads nowhere, a device, a FIFO or a socket.
    NotAFile,
    /// It holds nothing.
    Empty,
}

impl NoText {
    /// Why there is no text, without what to do about it.
    #[must_use]
    pub fn why(self, cap: u64) -> String {
        match self {
            NoText::Binary => "This file is binary, so it is not shown.".to_owned(),
            NoText::TooBig(size) => format!(
                "This file is {}, larger than the {} a preview shows.",
                bytes(size),
                bytes(cap)
            ),
            NoText::NotAFile => {
                "This is not a regular file, so there is nothing to show.".to_owned()
            }
            NoText::Empty => "This file is empty.".to_owned(),
        }
    }

    /// Whether a copy of it is worth saving: it holds something a preview does not show.
    #[must_use]
    pub const fn worth_saving(self) -> bool {
        matches!(self, NoText::Binary | NoText::TooBig(_))
    }

    /// The sentence, as the app says it: why, and where a copy goes.
    #[must_use]
    pub fn said(self, cap: u64) -> String {
        if self.worth_saving() {
            format!("{} Save to Downloads to open it.", self.why(cap))
        } else {
            self.why(cap)
        }
    }
}

/// The most of a file a preview reads and shows.
pub const PREVIEW_MOST: u32 = 256 * 1024;

/// What a preview shows of the first [`PREVIEW_MOST`] bytes of a file: its text, only when the whole file was
/// read, holds no NUL and is UTF-8; otherwise why there is none.
///
/// # Errors
/// Why the file is not shown as text.
pub fn text_of(chunk: FileChunk) -> Result<String, NoText> {
    if chunk.size > u64::from(PREVIEW_MOST) || !chunk.at_end() {
        return Err(NoText::TooBig(chunk.size));
    }
    if chunk.bytes.is_empty() {
        return Err(NoText::Empty);
    }
    if chunk.bytes.contains(&0) {
        return Err(NoText::Binary);
    }
    String::from_utf8(chunk.bytes).map_err(|_| NoText::Binary)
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

/// The folder `path` is in; the root is its own.
#[must_use]
pub fn parent(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rsplit_once('/') {
        Some((up, _)) if !up.is_empty() => up.to_owned(),
        _ => "/".to_owned(),
    }
}

/// What a save did: `saved hosts (2) to Downloads · 1.2 KB`.
#[must_use]
pub fn saved(name: &str, size: u64) -> String {
    format!("saved {name} to Downloads · {}", bytes(size))
}

/// A save that changed under it: its partial copy is gone.
pub const CHANGED: &str =
    "the file changed while it was being saved, so the copy was removed: try again";

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
