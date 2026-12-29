//! Noticing that files changed, for `watch` on an app and for the inputs of the tasks it waits for. The system says when
//! something happened under the folders that matter ([`doze_os::notice`]); while it says nothing, nothing runs. What it
//! says is only a reason to look: a look lists what the globs match and compares each file's size and modification time
//! with the last look, so something told twice, late, or for a file that ended up as it was, is no change.
//!
//! A change is reported once nothing has been told for `SETTLE`, so a save that writes twice, one that writes a new
//! file and renames it over the old, or a checkout that touches hundreds of files, is one change. In a project where
//! something is told all the time, each watcher is asked by itself: its files have settled when two looks at least
//! `SETTLE` apart find them the same. Those that do are reported after `LONGEST`, though others beside them never settle.
//!
//! Where the system does not tell (a network's disk, Linux without a watch left to give, Windows), the files are looked
//! at every `INTERVAL` while an app that is watched is awake, and `QUIET_STRIDE` times less often after a minute with
//! nothing changed. A change is then reported by the first look that finds no further one.
//!
//! An engine looks at all its instances' files in one `Hub`: ten watched apps have one stream and one look, and a
//! folder they share is listed once.

use crate::tasks::inputs;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How long nothing may happen to the files before what happened to them is one change. Longer than the system gathers
/// changes before it tells of them, and shorter than anybody waits.
const SETTLE: Duration = Duration::from_millis(120);

/// How long a change waits for all of its files to settle, at most: a log that is written without a pause must not keep a save
/// beside it from being noticed. That log itself is no save, for as long as it goes on.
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

/// One folder and the globs, relative to it, that matter in it. One that begins with `!` leaves out what it matches, and what
/// is in a folder that it matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Set {
    pub dir: PathBuf,
    pub globs: Vec<String>,
}

impl Set {
    /// The globs that files are looked for by.
    fn looked_for(&self) -> impl Iterator<Item = &String> {
        self.globs.iter().filter(|g| !g.starts_with('!'))
    }

    /// Whether `path` is a file of this set.
    #[must_use]
    pub fn has(&self, path: &Path) -> bool {
        let rel = self.within(path);
        let matches = |rel: &String| {
            let mut globs = self.looked_for().map(|g| inputs::slashed(g));
            globs.any(|g| inputs::matches(&g, rel))
        };
        rel.as_ref().is_some_and(matches) && !self.leaves_out(path)
    }

    /// Whether `path` is left out, though a glob may match it.
    fn leaves_out(&self, path: &Path) -> bool {
        let mut globs = self.globs.iter().filter_map(|g| g.strip_prefix('!'));
        globs.any(|g| {
            let g = inputs::slashed(g.trim_end_matches('/'));
            let is = |rel: String| {
                inputs::matches(&g, &rel) || inputs::matches(&format!("{g}/**"), &rel)
            };
            self.within(path).is_some_and(is)
        })
    }

    /// `path` as a glob has it.
    fn within(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(&self.dir).ok()?.to_string_lossy();
        Some(rel.replace(std::path::MAIN_SEPARATOR, "/"))
    }
}

/// A file as a look finds it, or a folder that was looked into.
#[derive(Debug, Clone, Copy)]
struct Print {
    size: u64,
    modified: Option<SystemTime>,
    /// When it, or its name, last changed ([`crate::saved_since::changed_at`]). It is no part of the comparison, for that is also when
    /// somebody only made it readable, say.
    changed: Option<SystemTime>,
    /// When it was made, where the disk says so.
    born: Option<SystemTime>,
    /// It is no file that changes, but where files come to.
    folder: bool,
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
    let gone = prev.iter().filter(|(p, _)| !cur.contains_key(*p));
    let files = other.chain(gone).filter(|(_, print)| !print.folder);
    files.map(|(p, _)| p.clone()).collect()
}

/// A file of a settled change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct One {
    pub(crate) path: PathBuf,
    /// When it was first written since the program was started; `None`: only before.
    pub(crate) first: Option<std::time::Instant>,
    /// It was not there before, or is gone: the nearest folder above it that was there and still is.
    pub(crate) place: Option<PathBuf>,
}

/// The files of a settled change, in order.
pub(crate) type Moved = Vec<One>;

/// A file of a change that still settles.
#[derive(Debug)]
struct Moving {
    first: Option<std::time::Instant>,
    /// When it was last seen to have moved.
    last: tokio::time::Instant,
    /// It was there before it moved.
    was: bool,
    place: PathBuf,
}

/// The nearest folder above `path` that `stays`, else the one it is in.
fn place(path: &Path, stays: impl Fn(&PathBuf) -> bool) -> PathBuf {
    let mut above = path.ancestors().skip(1).map(Path::to_path_buf);
    let near = above.find(stays);
    near.unwrap_or_else(|| path.parent().unwrap_or(path).to_path_buf())
}

/// The files of a first look that were written, or put there, from `begun` on. A time that is still to come says nothing. One
/// that was removed since is not known: that its folder changed can be for a file that no glob matches.
fn written_since(begun: SystemTime, cur: &Snapshot) -> BTreeSet<PathBuf> {
    let now = SystemTime::now();
    let since = |print: &Print| print.changed.is_some_and(|t| t > begun && t <= now);
    let new = cur
        .iter()
        .filter(|(_, print)| !print.folder && since(print));
    new.map(|(p, _)| p.clone()).collect()
}

/// One watcher's memory between looks: what it saw last, the files of a change still settling, and since when it does, when the
/// files last moved.
#[derive(Debug)]
struct Tracker {
    /// When the watching began: the first look comes a moment later, and what was saved until then counts.
    begun: SystemTime,
    /// When the program was started that is restarted for the files.
    started: SystemTime,
    prev: Option<Snapshot>,
    pending: BTreeMap<PathBuf, Moving>,
    since: tokio::time::Instant,
    last_change: tokio::time::Instant,
    /// The last look came upon a file that was written less than [`SETTLE`] before it: a busy system tells late.
    fresh: bool,
}

impl Tracker {
    fn new(now: tokio::time::Instant) -> Tracker {
        Tracker {
            begun: SystemTime::now(),
            started: SystemTime::now(),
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
        if moved.is_empty() {
            self.prev = Some(cur);
            return false;
        }
        if self.pending.is_empty() {
            self.since = now;
        }
        for p in moved {
            let at = self.since_the_start(cur.get(&p), now);
            let was = self.was(&p, &cur);
            let place = place(&p, |f| cur.contains_key(f) && self.was(f, &cur));
            let new = Moving {
                first: None,
                last: now,
                was,
                place,
            };
            let moving = self.pending.entry(p).or_insert(new);
            (moving.first, moving.last) = (moving.first.or(at), now);
        }
        self.prev = Some(cur);
        self.last_change = now;
        true
    }

    /// Whether `path` was there at the last look, or, at the first one, when the watching began.
    fn was(&self, path: &Path, cur: &Snapshot) -> bool {
        match &self.prev {
            Some(prev) => prev.contains_key(path),
            None => {
                let born = cur.get(path).and_then(|print| print.born);
                born.is_none_or(|born| born <= self.begun)
            }
        }
    }

    /// When the file was written that a look found like this at `now`; `None`: before the program was started. A log goes on, so
    /// that is not known later.
    fn since_the_start(
        &self,
        print: Option<&Print>,
        now: tokio::time::Instant,
    ) -> Option<std::time::Instant> {
        let now = now.into_std();
        let Some(written) = print.and_then(|p| p.changed) else {
            return Some(now);
        };
        let ago = written.elapsed().unwrap_or_default();
        (written >= self.started).then(|| now.checked_sub(ago).unwrap_or(now))
    }

    /// The program is started now.
    fn starts(&mut self) {
        self.started = SystemTime::now();
        for moving in self.pending.values_mut() {
            moving.first = None;
        }
    }

    /// The change that has settled, if there is one: `quiet` says that all of it has, or it has waited for [`LONGEST`], and some
    /// of its files have.
    fn settled(&mut self, quiet: bool, now: tokio::time::Instant) -> Option<Moved> {
        let long = now.saturating_duration_since(self.since) >= LONGEST;
        if self.pending.is_empty() || !quiet && !long {
            return None;
        }
        let has = |_: &PathBuf, m: &mut Moving| quiet || m.last + SETTLE <= now;
        let settled = self.pending.extract_if(.., has);
        let settled: Vec<_> = settled.collect();
        let is = |p: &PathBuf| self.prev.as_ref().is_some_and(|now| now.contains_key(p));
        let one = |(path, m): (PathBuf, Moving)| One {
            place: (!m.was || !is(&path)).then_some(m.place),
            first: m.first,
            path,
        };
        let settled: Moved = settled.into_iter().map(one).collect();
        self.since = now;
        (!settled.is_empty()).then_some(settled)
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
