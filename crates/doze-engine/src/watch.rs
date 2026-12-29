//! Noticing that files changed, for `watch` on an app and for the inputs of the tasks it waits for (Go's
//! `internal/watch`). It polls, as Go chose: once an interval it lists what the globs match and compares each file's
//! size and modification time with the last look. A kernel notification holds a descriptor per watched file on macOS,
//! which a large repository runs out of; a poll costs a stat per matched file, once a second, only while the app is
//! awake. After a minute with nothing changed it looks a third as often, and back at once on a change: nobody is
//! editing then, and the first save of a new session is noticed within a few seconds. A change is reported once the
//! files have been quiet for an interval, so a save that writes twice, or a checkout that touches a hundred files, is
//! one change. An engine looks at all its instances' files in one `Hub`: ten watched apps cost one wakeup and one
//! look a gap, and a folder they share is listed once.

use crate::tasks::inputs;
use doze_order::Order;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How often the files are looked at.
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(1);

/// After this many intervals with nothing changed, the files are quiet: looked at [`QUIET_STRIDE`] times less often.
const QUIET_AFTER: u32 = 60;

/// How many intervals apart the looks are while the files are quiet.
const QUIET_STRIDE: u32 = 3;

/// The wait before the next look: the interval, or [`QUIET_STRIDE`] of them once nothing has changed for
/// [`QUIET_AFTER`] intervals and no change waits to settle.
fn next_gap(interval: Duration, unchanged_for: Duration, settling: bool) -> Duration {
    if !settling && unchanged_for >= interval * QUIET_AFTER {
        interval * QUIET_STRIDE
    } else {
        interval
    }
}

/// One folder and the globs, relative to it, that matter in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Set {
    pub dir: PathBuf,
    pub globs: Vec<String>,
}

/// A file's size and modification time.
type Look = (u64, Option<SystemTime>);

/// Every matched file, looked at.
type Snapshot = BTreeMap<PathBuf, Look>;

/// How long after a save another one may leave the same time in the file: a few milliseconds on Linux, two seconds on a FAT disk.
const SAME_TIME: Duration = Duration::from_secs(2);

/// A file's look; `None`: there is none. A pipe has another time after each read of it, which is no save, so it has none.
fn look_of(path: &Path) -> Option<Look> {
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some((m.len(), m.modified().ok()))
}

/// How a file was before somebody read it. A watcher that is told so misses no save between that and its own first look, which
/// may come late on a busy machine.
#[derive(Debug, Clone)]
pub(crate) struct Before {
    path: PathBuf,
    look: Option<Look>,
}

impl Before {
    pub(crate) fn of(path: &Path) -> Before {
        Before {
            path: path.to_path_buf(),
            look: look_of(path),
        }
    }

    /// For one who can compare what is in the file: when it was saved only just now, the next save may leave the same time and
    /// size, so the first look at it is a change in any case.
    pub(crate) fn for_comparing(mut self) -> Before {
        let long_ago = |at: &SystemTime| at.elapsed().is_ok_and(|ago| ago >= SAME_TIME);
        if let Some((_, at)) = &mut self.look {
            *at = at.filter(long_ago);
        }
        self
    }
}

fn snapshot(sets: &[Set]) -> Snapshot {
    let mut out = Snapshot::new();
    for s in sets {
        for rel in inputs::files(&s.dir, &s.globs) {
            let p = s.dir.join(&rel);
            if let Some(look) = look_of(&p) {
                out.insert(p, look);
            }
        }
    }
    out
}

/// The paths that differ between two looks, sorted: changed, added or gone.
fn changed(prev: &Snapshot, cur: &Snapshot) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = cur
        .iter()
        .filter(|(p, sig)| prev.get(*p) != Some(sig))
        .map(|(p, _)| p.clone())
        .collect();
    out.extend(prev.keys().filter(|p| !cur.contains_key(*p)).cloned());
    out.order();
    out
}

/// One watcher's memory between looks: what it saw last, the first path of a change still settling, when the files
/// last moved.
#[derive(Debug)]
struct Tracker {
    prev: Option<Snapshot>,
    /// A file of which more is known than the first look tells.
    before: Option<Before>,
    pending: Option<PathBuf>,
    last_change: tokio::time::Instant,
}

impl Tracker {
    fn new(now: tokio::time::Instant) -> Tracker {
        Tracker {
            prev: None,
            before: None,
            pending: None,
            last_change: now,
        }
    }

    /// Takes in a look: the first is the baseline, but for the file that was looked at before; a difference starts (or extends) a change; a look with no
    /// difference after one gives the change's first path, to report.
    fn look(&mut self, cur: Snapshot, now: tokio::time::Instant) -> Option<PathBuf> {
        if let Some(before) = self.before.take() {
            let mut baseline = cur.clone();
            match before.look {
                Some(look) => baseline.insert(before.path, look),
                None => baseline.remove(&before.path),
            };
            self.prev = Some(baseline);
        }
        let first = self
            .prev
            .as_ref()
            .map(|prev| changed(prev, &cur).into_iter().next());
        self.prev = Some(cur);
        match first {
            None => None,
            Some(Some(path)) => {
                // Still changing: wait for quiet, keeping the first path seen.
                self.pending.get_or_insert(path);
                self.last_change = now;
                None
            }
            Some(None) => self.pending.take(),
        }
    }

    /// The wait before its next look.
    fn gap(&self, interval: Duration, now: tokio::time::Instant) -> Duration {
        next_gap(
            interval,
            now.saturating_duration_since(self.last_change),
            self.pending.is_some(),
        )
    }
}

async fn look_at(sets: Vec<Set>) -> Option<(Vec<Set>, Snapshot)> {
    doze_os::task::blocking(move || {
        let s = snapshot(&sets);
        (sets, s)
    })
    .await
    .ok()
}

/// Calls `on_change` with the first changed path each time the files have changed and then been quiet for an interval,
/// until the future is dropped. `on_change` is awaited before the next look, and what it wrote is not a change.
pub async fn poll<F, Fut>(sets: Vec<Set>, interval: Duration, mut on_change: F)
where
    F: FnMut(PathBuf) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let interval = if interval.is_zero() {
        DEFAULT_INTERVAL
    } else {
        interval
    };
    let mut track = Tracker::new(tokio::time::Instant::now());
    let Some((mut sets, first)) = look_at(sets).await else {
        return;
    };
    track.look(first, tokio::time::Instant::now());
    let mut next = tokio::time::Instant::now() + interval;
    loop {
        tokio::time::sleep_until(next).await;
        let Some((s, cur)) = look_at(sets).await else {
            return;
        };
        sets = s;
        if let Some(path) = track.look(cur, tokio::time::Instant::now()) {
            on_change(path).await;
            let Some((s, after)) = look_at(sets).await else {
                return;
            };
            sets = s;
            track.prev = Some(after);
        }
        // Each look a gap after the last one was due, or after now if that has passed (a slow look delays the rest).
        let now = tokio::time::Instant::now();
        next = (next + track.gap(interval, now)).max(now);
    }
}

#[path = "watch_hub.rs"]
mod hub;
pub(crate) use hub::{Hub, React, Watching};

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use std::sync::{Arc, Mutex};

    fn write(p: &std::path::Path, body: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    /// Go's `TestAChangeIsReportedOnceAfterItSettles`: a file outside the globs is not a change; a burst is one change;
    /// a removal is a change.
    #[tokio::test]
    async fn a_change_is_reported_once_after_it_settles() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().to_path_buf();
        write(&dir.join("main.go"), "package main");
        write(&dir.join("notes.txt"), "not watched");
        let got = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
        let seen = got.clone();
        let sets = vec![Set {
            dir: dir.clone(),
            globs: vec!["**/*.go".into()],
        }];
        let task = tokio::spawn(poll(sets, Duration::from_millis(100), move |p| {
            seen.lock().unwrap().push(p);
            async {}
        }));
        let count = || got.lock().unwrap().len();
        tokio::time::sleep(Duration::from_millis(250)).await;
        write(&dir.join("notes.txt"), "edited, but not matched");
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(count(), 0, "a file outside the globs was reported");
        for i in 0..5 {
            write(&dir.join("main.go"), &format!("package main // {i}"));
            write(&dir.join("sub/x.go"), "package sub");
        }
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(
            count(),
            1,
            "one burst, one change: {:?}",
            got.lock().unwrap()
        );
        let first = got.lock().unwrap()[0].clone();
        assert!(
            first.ends_with("main.go") || first.ends_with("sub/x.go"),
            "{first:?}"
        );
        std::fs::remove_file(dir.join("main.go")).unwrap();
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(count(), 2, "a removal is a change");
        task.abort();
    }

    /// One watched folder with `main.go` in it, and a count of the changes `poll` reports there.
    fn watched() -> (tempfile::TempDir, PathBuf, Arc<Mutex<usize>>, Vec<Set>) {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("main.go");
        write(&file, "package main");
        let sets = vec![Set {
            dir: t.path().to_path_buf(),
            globs: vec!["*.go".into()],
        }];
        (t, file, Arc::new(Mutex::new(0)), sets)
    }

    /// After a minute of nothing the looks are three intervals apart; a change still waits for one quiet interval, so
    /// it is reported within four of them, and the looks are one interval apart again after it.
    #[test]
    fn quiet_files_are_looked_at_less_often_until_they_change() {
        let i = Duration::from_secs(1);
        assert_eq!(next_gap(i, Duration::from_secs(59), false), i);
        assert_eq!(next_gap(i, Duration::from_secs(60), false), i * 3);
        assert_eq!(
            next_gap(i, Duration::from_secs(600), true),
            i,
            "a change settling is looked at each interval"
        );
        assert_eq!(next_gap(i, Duration::ZERO, false), i);
    }

    /// A change after a long quiet is still noticed, a few intervals late at most.
    #[tokio::test(start_paused = true)]
    async fn a_change_after_a_long_quiet_is_reported() {
        let (_t, file, got, sets) = watched();
        let seen = got.clone();
        let task = tokio::spawn(poll(sets, STEP, move |_| {
            *seen.lock().unwrap() += 1;
            async {}
        }));
        tokio::time::sleep(STEP * 100 + STEP / 2).await;
        write(&file, "package main // after a long quiet");
        tokio::time::sleep(STEP * 5).await;
        assert_eq!(*got.lock().unwrap(), 1, "the change was reported");
        task.abort();
    }

    /// The clock is paused, so ticks fall at 100 ms steps exactly and the edits between them (at 50, 150, ...) land in
    /// a known interval each: the look is a blocking task, which holds the paused clock until it is done.
    const STEP: Duration = Duration::from_millis(100);

    /// Edits that go on for several intervals are one change, reported only once they stop: nothing while the files are
    /// still changing.
    #[tokio::test(start_paused = true)]
    async fn nothing_is_reported_while_the_files_keep_changing() {
        let (_t, file, got, sets) = watched();
        let seen = got.clone();
        let task = tokio::spawn(poll(sets, STEP, move |_| {
            *seen.lock().unwrap() += 1;
            async {}
        }));
        tokio::time::sleep(STEP / 2).await;
        for i in 0..4 {
            // A longer body each time, so the size alone tells every look that it changed.
            write(&file, &format!("package main {}", "/".repeat(i + 1)));
            tokio::time::sleep(STEP).await;
        }
        assert_eq!(*got.lock().unwrap(), 0, "reported while still changing");
        tokio::time::sleep(STEP * 2).await;
        assert_eq!(*got.lock().unwrap(), 1, "reported once quiet");
        task.abort();
    }

    /// What the reaction writes to a watched file is not a change, so a reaction that edits what it watches does not
    /// run again on its own edit.
    #[tokio::test(start_paused = true)]
    async fn what_the_reaction_writes_is_not_a_change() {
        let (_t, file, got, sets) = watched();
        let (seen, own) = (got.clone(), file.clone());
        let task = tokio::spawn(poll(sets, STEP, move |_| {
            let n = {
                let mut n = seen.lock().unwrap();
                *n += 1;
                *n
            };
            write(
                &own,
                &format!("package main // formatted {}", "/".repeat(n)),
            );
            async {}
        }));
        tokio::time::sleep(STEP / 2).await;
        write(&file, "package main // edited");
        tokio::time::sleep(STEP * 3).await;
        assert_eq!(*got.lock().unwrap(), 1, "the edit was reported");
        tokio::time::sleep(STEP * 10).await;
        assert_eq!(
            *got.lock().unwrap(),
            1,
            "the reaction's own write was reported"
        );
        task.abort();
    }
}
