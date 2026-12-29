//! Noticing that files changed, for `watch` on an app and for the inputs of the tasks it waits for. The system says when
//! something happened under the folders that matter ([`doze_os::notice`]); while it says nothing, nothing runs. What it
//! says is only a reason to look: a look lists what the globs match and compares each file's size and modification time
//! with the last look, so something told twice, late, or for a file that ended up as it was, is no change.
//!
//! A change is reported once nothing has been told for `SETTLE`, so a save that writes twice, one that writes a new
//! file and renames it over the old, or a checkout that touches hundreds of files, is one change. In a project where
//! something is told all the time, each watcher is asked by itself: its files have settled when two looks at least
//! `SETTLE` apart find them the same. Files that never settle are reported all the same after `LONGEST`.
//!
//! Where the system does not tell (a network's disk, Linux without a watch left to give, Windows), the files are looked
//! at every `INTERVAL` while an app that is watched is awake, and `QUIET_STRIDE` times less often after a minute with
//! nothing changed. A change is then reported by the first look that finds no further one.
//!
//! An engine looks at all its instances' files in one `Hub`: ten watched apps have one stream and one look, and a
//! folder they share is listed once.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// How long nothing may happen to the files before what happened to them is one change. Longer than the system gathers
/// changes before it tells of them, and shorter than anybody waits.
const SETTLE: Duration = Duration::from_millis(120);

/// How long a change waits for its files to settle, at most: a log that is written without a pause must not keep a save
/// beside it from being noticed.
const LONGEST: Duration = Duration::from_secs(5);

/// How often the files are looked at where the system does not tell.
const INTERVAL: Duration = Duration::from_secs(1);

/// After this many intervals with nothing changed, the files are quiet: looked at `QUIET_STRIDE` times less often.
const QUIET_AFTER: u32 = 60;

/// How many intervals apart the looks are while the files are quiet.
const QUIET_STRIDE: u32 = 3;

/// The wait before the next look: the interval, or [`QUIET_STRIDE`] of them once nothing has changed for
/// [`QUIET_AFTER`] intervals and no change waits to settle.
fn next_gap(unchanged_for: Duration, settling: bool) -> Duration {
    if !settling && unchanged_for >= INTERVAL * QUIET_AFTER {
        INTERVAL * QUIET_STRIDE
    } else {
        INTERVAL
    }
}

/// One folder and the globs, relative to it, that matter in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Set {
    pub dir: PathBuf,
    pub globs: Vec<String>,
}

impl Set {
    /// Whether one of the globs matches `path`.
    pub(crate) fn has(&self, path: &std::path::Path) -> bool {
        let Ok(rel) = path.strip_prefix(&self.dir) else {
            return false;
        };
        let rel = rel.to_string_lossy();
        let rel = rel.replace(std::path::MAIN_SEPARATOR, "/");
        let mut globs = self.globs.iter().map(|g| crate::tasks::inputs::slashed(g));
        globs.any(|g| crate::tasks::inputs::matches(&g, &rel))
    }
}

/// A file as a look finds it.
#[derive(Debug, Clone, Copy)]
struct Print {
    size: u64,
    modified: Option<SystemTime>,
    /// When it, or its name, last changed ([`crate::saved_since::changed_at`]). It is no part of the comparison, for that is also when
    /// somebody only made it readable, say.
    changed: Option<SystemTime>,
}

impl PartialEq for Print {
    fn eq(&self, other: &Print) -> bool {
        (self.size, self.modified) == (other.size, other.modified)
    }
}

/// Every matched file.
type Snapshot = BTreeMap<PathBuf, Print>;

/// The paths that differ between two looks: changed, added or gone.
fn changed(prev: &Snapshot, cur: &Snapshot) -> BTreeSet<PathBuf> {
    let other = cur.iter().filter(|(p, sig)| prev.get(*p) != Some(sig));
    let gone = prev.keys().filter(|p| !cur.contains_key(*p));
    other.map(|(p, _)| p).chain(gone).cloned().collect()
}

/// The files of a settled change, in order, each with when it was last seen to have moved.
pub(crate) type Moved = Vec<(PathBuf, std::time::Instant)>;

/// The files of a first look that were written, or put there, from `begun` on. A time that is still to come says nothing.
fn written_since(begun: SystemTime, cur: &Snapshot) -> BTreeSet<PathBuf> {
    let now = SystemTime::now();
    let since = |print: &Print| print.changed.is_some_and(|t| t > begun && t <= now);
    let new = cur.iter().filter(|(_, print)| since(print));
    new.map(|(p, _)| p.clone()).collect()
}

/// One watcher's memory between looks: what it saw last, the paths of a change still settling, each with when it moved last, and since when it does,
/// when the files last moved.
#[derive(Debug)]
struct Tracker {
    /// When the watching began: the first look comes a moment later, and what was saved until then counts.
    begun: SystemTime,
    prev: Option<Snapshot>,
    pending: BTreeMap<PathBuf, tokio::time::Instant>,
    since: tokio::time::Instant,
    last_change: tokio::time::Instant,
    /// The last look came upon a file that was written less than [`SETTLE`] before it: a busy system tells late.
    fresh: bool,
}

impl Tracker {
    fn new(now: tokio::time::Instant) -> Tracker {
        Tracker {
            begun: SystemTime::now(),
            prev: None,
            pending: BTreeMap::new(),
            since: now,
            last_change: now,
            fresh: false,
        }
    }

    /// Takes in a look: the first is the baseline for the next; a difference starts a change, or belongs to the one that is settling.
    /// Whether there was one.
    fn look(&mut self, cur: Snapshot, now: tokio::time::Instant) -> bool {
        let moved = match &self.prev {
            Some(prev) => changed(prev, &cur),
            None => written_since(self.begun, &cur),
        };
        let just = |p: &PathBuf| {
            let written = cur.get(p).and_then(|print| print.modified);
            let ago = written.and_then(|t| t.elapsed().ok());
            ago.is_some_and(|ago| ago < SETTLE)
        };
        self.fresh = moved.iter().any(just);
        self.prev = Some(cur);
        if moved.is_empty() {
            return false;
        }
        if self.pending.is_empty() {
            self.since = now;
        }
        self.pending.extend(moved.into_iter().map(|p| (p, now)));
        self.last_change = now;
        true
    }

    /// The change that has settled, if there is one: `quiet` says so, or it has waited for [`LONGEST`].
    fn settled(&mut self, quiet: bool, now: tokio::time::Instant) -> Option<Moved> {
        let long = now.saturating_duration_since(self.since) >= LONGEST;
        if self.pending.is_empty() || !quiet && !long {
            return None;
        }
        let moved = std::mem::take(&mut self.pending).into_iter();
        Some(moved.map(|(p, at)| (p, at.into_std())).collect())
    }

    /// The wait before its next look, where the files have to be looked at.
    fn gap(&self, now: tokio::time::Instant) -> Duration {
        next_gap(
            now.saturating_duration_since(self.last_change),
            !self.pending.is_empty(),
        )
    }
}

#[path = "watch_places.rs"]
mod places;

#[path = "watch_hub.rs"]
mod hub;
pub(crate) use hub::{Hub, React, Watching};

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
