//! A container's Files tab, without the UI: what a listing and a preview show, the path bar's parts, and a save to
//! Downloads. The engine reads the container's own files (`container.files`, `container.read`), so a minimal image
//! with no shell is browsed like any other; the tab is view-only (nothing is edited, uploaded, deleted or renamed).
//! Looking never wakes anything: while the VM sleeps the tab says so and offers Wake, which wakes the VM only.

use std::path::Path;

use doze_containers_client::Fault;
use doze_containers_client::control::FileChunk;
pub use doze_containers_client::control::{DirEntry, DirListing, EntryKind, VmPhase};
use doze_containers_client::files::{NotSaved, asleep, unknown_op};
pub use doze_containers_view::files::PREVIEW_MOST;
use doze_containers_view::files::{NoText, text_of};

#[path = "files_fixture.rs"]
pub mod fixture;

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
    match text_of(chunk) {
        Ok(text) => Preview::Text(text),
        Err(why) => Preview::NoText(why),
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

pub use doze_containers_view::files::{base, child};

/// Saves the file whose parts `read(offset)` gives into `dir` under its own name (a number added when that is
/// taken), part by part ([`doze_containers_client::files::save`]). Returns the saved copy's name and size.
///
/// # Errors
/// The engine's refusal, the file changing, or the folder refusing the copy, in words; nothing is left behind.
pub fn save(
    dir: &Path,
    name: &str,
    read: impl FnMut(u64) -> Result<FileChunk, Fault>,
) -> Result<(String, u64), String> {
    doze_containers_client::files::save(dir, name, read)
        .map(|saved| (saved.name, saved.size))
        .map_err(|why| match why {
            NotSaved::Engine(f) => f.message,
            NotSaved::Changed => doze_containers_view::files::CHANGED.to_owned(),
            NotSaved::Disk(why) => why,
        })
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
