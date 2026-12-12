//! What a container's Files tab says: its table's figures, why a folder or a file cannot be shown, and what a
//! save did. The tab is view-only: it lists, previews and saves a copy, and says so; it edits, uploads, deletes and
//! renames nothing.

use doze_containers_proto::files::{DirEntry, DirListing, EntryKind};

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
    /// The sentence.
    #[must_use]
    pub fn said(self, cap: u64) -> String {
        match self {
            NoText::Binary => {
                "This file is binary, so it is not shown. Save to Downloads to open it.".to_owned()
            }
            NoText::TooBig(size) => format!(
                "This file is {}, larger than the {} a preview shows. Save to Downloads to open it.",
                bytes(size),
                bytes(cap)
            ),
            NoText::NotAFile => {
                "This is not a regular file, so there is nothing to show.".to_owned()
            }
            NoText::Empty => "This file is empty.".to_owned(),
        }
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
