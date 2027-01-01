//! One task for every `watch` of an engine (see [`Hub`]).

use super::places::Place;
use super::{INTERVAL, Moved, QUIET_STRIDE, SETTLE, Set, Snapshot, Tracker};
use doze_os::notice::{Notice, Tell, Told};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::time::Instant;

/// How often one look is made again because a folder came to it that was not watched yet. Each time more is watched, so
/// it ends by itself; a program that makes folders without end does not hold it.
const ROUNDS: usize = 4;

/// The next look aligned to `epoch`: `t`, moved later to the first multiple of `gap` after `epoch`. The quiet stride is
/// a whole number of intervals, so a quiet look also falls on an instant a busy one would.
fn aligned(t: Instant, gap: Duration, epoch: Instant) -> Instant {
    let gap_ns = gap.as_nanos().max(1);
    let since = t.saturating_duration_since(epoch).as_nanos();
    let steps = since.div_ceil(gap_ns);
    u64::try_from(steps.saturating_mul(gap_ns)).map_or(t, |ns| epoch + Duration::from_nanos(ns))
}

/// What one watcher does with a settled change. It must not block: the hub's lock is held.
pub(crate) type React = Box<dyn Fn(Moved) + Send>;

struct Sub {
    sets: Vec<Set>,
    track: Tracker,
    react: React,
}

#[derive(Default)]
struct HubState {
    next_id: u64,
    subs: BTreeMap<u64, Sub>,
    /// Whether the hub's task runs (it ends when the last watcher goes, and starts again with the next).
    running: bool,
}

/// What the system told of last, and where that has to be to matter. Its own lock: it is told on a thread of the
/// system's, which must not wait for a look.
#[derive(Default)]
struct Stir {
    places: Mutex<Vec<Place>>,
    last: Mutex<Option<Instant>>,
    came: tokio::sync::Notify,
}

impl Stir {
    fn told(&self, what: Told<'_>) {
        let places = lock(&self.places);
        let matters = match what {
            Told::Anything => true,
            Told::File(at) => places.iter().any(|p| p.concerns(at, false)),
            Told::Folder(at) => places.iter().any(|p| p.concerns(at, true)),
        };
        drop(places);
        if matters {
            self.now();
        }
    }

    fn now(&self) {
        *lock(&self.last) = Some(Instant::now());
        self.came.notify_one();
    }

    fn last(&self) -> Option<Instant> {
        *lock(&self.last)
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Every watcher of one engine, served by one task: one stream of what the system tells, one blocking look and one stat
/// per file for a change, however many apps watch (market's seven Go and Python apps all watch `platform/**/*.go`). Each
/// watcher keeps its own memory of the files. With no watcher there is no task, no stream and no timer.
pub(crate) struct Hub {
    state: Mutex<HubState>,
    /// A watcher came (its baseline is taken at once) or went.
    poke: tokio::sync::Notify,
    stir: Arc<Stir>,
    /// The system is asked to tell; tests of the looks on a timer say no.
    asks: bool,
    /// It was said that the files are looked at on a timer, and why. Said once.
    said: std::sync::Once,
    epoch: Instant,
}

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hub").finish_non_exhaustive()
    }
}

impl Hub {
    pub(crate) fn new() -> Arc<Hub> {
        Hub::that_asks(true)
    }

    fn that_asks(asks: bool) -> Arc<Hub> {
        Arc::new(Hub {
            state: Mutex::new(HubState::default()),
            poke: tokio::sync::Notify::new(),
            stir: Arc::default(),
            asks,
            said: std::sync::Once::new(),
            epoch: Instant::now(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, HubState> {
        lock(&self.state)
    }

    /// Watches `sets` until the returned [`Watching`] drops; `react` gets each settled change's paths.
    pub(crate) fn watch(self: &Arc<Hub>, sets: Vec<Set>, react: React) -> Watching {
        let id = {
            let mut st = self.lock();
            let id = st.next_id;
            st.next_id += 1;
            st.subs.insert(
                id,
                Sub {
                    sets,
                    track: Tracker::new(Instant::now()),
                    react,
                },
            );
            if !st.running {
                st.running = true;
                doze_os::task::spawn(hub_loop(Arc::downgrade(self)));
            }
            id
        };
        self.poke.notify_one();
        Watching {
            hub: Arc::downgrade(self),
            id,
        }
    }

    /// Every distinct folder and glob any watcher wants, one glob each (a glob is walked from its own root, so splitting
    /// costs nothing, and a glob two apps share is walked once), or `None` (and the task is to end) with no watcher left.
    fn wanted(&self) -> Option<Vec<Glob>> {
        let mut st = self.lock();
        if st.subs.is_empty() {
            st.running = false;
            return None;
        }
        let mut globs: Vec<Glob> = Vec::new();
        for s in st.subs.values().flat_map(|s| &s.sets) {
            for g in s.looked_for() {
                let one = (s.dir.clone(), g.clone());
                if !globs.contains(&one) {
                    globs.push(one);
                }
            }
        }
        Some(globs)
    }

    /// Hands each watcher its part of a look, and reports what has settled ([`Seen`]). The gap before the next look on a timer, and whether
    /// a change is still settling. A watcher that came while the look was under way, wanting a glob it did not cover, is
    /// left for the next look: half a baseline would make every file it missed look added a look later, and restart its
    /// app for nothing.
    fn take(&self, looked: &[(Glob, Snapshot)], seen: Seen) -> (Duration, bool) {
        let now = Instant::now();
        let mut st = self.lock();
        let (mut gap, mut settling) = (INTERVAL * QUIET_STRIDE, false);
        for sub in st.subs.values_mut() {
            let covered = sub.sets.iter().all(|s| {
                s.looked_for()
                    .all(|g| looked.iter().any(|((d, l), _)| *d == s.dir && l == g))
            });
            if !covered {
                gap = INTERVAL;
                continue;
            }
            let mut cur = Snapshot::new();
            for s in &sub.sets {
                for ((dir, glob), snap) in looked {
                    if s.dir == *dir && s.globs.contains(glob) {
                        let its = snap.iter().filter(|(p, _)| !s.leaves_out(p));
                        cur.extend(its.map(|(p, sig)| (p.clone(), *sig)));
                    }
                }
            }
            let moved = sub.track.look(cur, now);
            let quiet = match seen {
                Seen::OnTimer => !moved,
                Seen::Quiet => !sub.track.fresh,
                Seen::Stirred(began) => !moved && sub.track.last_change + SETTLE <= began,
            };
            if let Some(paths) = sub.track.settled(quiet, now) {
                (sub.react)(paths);
            }
            settling |= !sub.track.pending.is_empty();
            gap = gap.min(sub.track.gap(now));
        }
        (gap, settling)
    }

    /// Says, the first time, that the files are looked at on a timer.
    fn say_why(&self, why: &std::io::Error) {
        self.said.call_once(|| {
            tracing::warn!(
                "watched files are looked at every second, for nothing tells of a change: {why}"
            );
        });
    }
}

/// What is known when a look is made of whether the files have settled.
#[derive(Debug, Clone, Copy)]
enum Seen {
    /// Nothing tells of changes: those have settled to which this look finds no further one.
    OnTimer,
    /// Nothing has been told for [`SETTLE`]: all have.
    Quiet,
    /// Something was told since, of whatever files: a watcher's have when this look, begun then, finds them as they were
    /// [`SETTLE`] before.
    Stirred(Instant),
}

/// The longest wait between two looks while something is told all the time, after a look that took `took`: ten times that,
/// so that the looks cost a tenth of a core, but no longer than [`INTERVAL`]. So where one look takes longer than a tenth of a second
/// they cost more: about a third of a core with 30,000 files. A save beside such noise is noticed after two looks, and that
/// matters more.
fn at_latest(took: Duration) -> Duration {
    (took * 10).clamp(SETTLE * 2, INTERVAL)
}

/// A folder and one glob in it.
type Glob = (PathBuf, String);

/// When the look after one due at `due` falls: a gap on from `due`, on the grid; a look that ran late (past that) goes to
/// the next grid point after now. Stepping from the due instant, not from when the look ended, keeps a look that took a
/// few milliseconds from rounding up a whole extra gap.
fn next_look(due: Instant, now: Instant, gap: Duration, epoch: Instant) -> Instant {
    aligned((due + gap).max(now), gap, epoch)
}

/// Why a look is made.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    /// Its time has come.
    Due,
    /// A watcher came or went.
    Poked,
}

/// Waits for the next look: `due`, or a watcher that comes or goes, or [`SETTLE`] after the last thing told; when that
/// goes on, no longer than `most` after the first.
async fn next(h: &Hub, mut due: Option<Instant>, most: Duration) -> Why {
    let mut latest = due.map(|_| Instant::now() + most);
    loop {
        let time = async {
            match due {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = time => return Why::Due,
            () = h.poke.notified() => return Why::Poked,
            () = h.stir.came.notified() => {
                let latest = *latest.get_or_insert_with(|| Instant::now() + most);
                due = h.stir.last().map(|t| (t + SETTLE).min(latest));
            }
        }
    }
}

// For the tests of `saved.rs`.
#[cfg(all(test, unix))]
impl Hub {
    /// No look is made until [`Hub::go_on`]: as on a machine that is too busy for it.
    pub(crate) fn hold(&self) {
        self.lock().running = true;
    }

    pub(crate) fn go_on(self: &Arc<Hub>) {
        doze_os::task::spawn(hub_loop(Arc::downgrade(self)));
    }
}

async fn hub_loop(hub: std::sync::Weak<Hub>) {
    let mut due = None;
    let mut notice = None;
    let mut most = at_latest(Duration::ZERO);
    loop {
        let Some(h) = hub.upgrade() else {
            return;
        };
        let why = next(&h, due, most).await;
        let Some(globs) = h.wanted() else {
            return;
        };
        let began = Instant::now();
        // One that was refused is asked for again when the watchers change, not at each look on the timer.
        if notice.is_none() && why == Why::Poked {
            notice = open(&h);
        }
        let stir = h.stir.clone();
        let look = doze_os::task::blocking(move || {
            let looked = look(&globs, notice.as_mut(), &stir);
            (notice, looked)
        });
        // A look that failed (it panicked) says nothing: an empty one would read as every file deleted.
        let Ok((kept, (looked, refused))) = look.await else {
            notice = None;
            due = Some(Instant::now() + INTERVAL);
            continue;
        };
        most = at_latest(began.elapsed());
        notice = kept;
        if let Some(e) = refused {
            h.say_why(&e);
            notice = None;
        }
        due = if notice.is_some() {
            // A look for a new watcher can come upon half a change of another's files, before that is told.
            let last = h.stir.last();
            let quiet = why == Why::Due && last.is_none_or(|t| t + SETTLE <= began);
            let seen = if quiet {
                Seen::Quiet
            } else {
                Seen::Stirred(began)
            };
            let (_, settling) = h.take(&looked, seen);
            settling.then(|| last.map_or(began, |t| t.max(began)) + SETTLE)
        } else {
            let (gap, _) = h.take(&looked, Seen::OnTimer);
            let was = due.filter(|_| why == Why::Due).unwrap_or(began);
            Some(next_look(was, Instant::now(), gap, h.epoch))
        };
    }
}

/// Asks the system to tell. `None`, and said, when it does not.
fn open(h: &Hub) -> Option<Notice> {
    if !h.asks {
        return None;
    }
    let stir = h.stir.clone();
    let tell: Tell = Arc::new(move |what| stir.told(what));
    Notice::new(tell).map_err(|e| h.say_why(&e)).ok()
}

/// Looks at every glob, with every folder of it watched before it is listed. Why not all of it can be watched, if so.
fn look(
    globs: &[Glob],
    mut notice: Option<&mut Notice>,
    stir: &Stir,
) -> (Vec<(Glob, Snapshot)>, Option<std::io::Error>) {
    for round in 1.. {
        let mut looked = Vec::new();
        let mut places = Vec::new();
        for g in globs {
            let (place, files) = Place::look(&g.0, &g.1);
            looked.push((g.clone(), files));
            places.push(place);
        }
        let Some(notice) = notice.as_deref_mut() else {
            return (looked, None);
        };
        let tops: Vec<PathBuf> = places.iter().flat_map(|p| p.tops.clone()).collect();
        let under: Vec<PathBuf> = places.iter().flat_map(|p| p.under.clone()).collect();
        *lock(&stir.places) = places;
        match notice.cover(&tops, &under) {
            Ok(true) if round < ROUNDS => {}
            Ok(more) => {
                if more {
                    // What came last was not looked at once more: a little later, then.
                    stir.now();
                }
                return (looked, None);
            }
            Err(e) => return (looked, Some(e)),
        }
    }
    (Vec::new(), None)
}

/// One watcher of a [`Hub`]; dropping it stops the watching.
pub(crate) struct Watching {
    hub: std::sync::Weak<Hub>,
    id: u64,
}

impl std::fmt::Debug for Watching {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watching").field("id", &self.id).finish()
    }
}

impl Watching {
    /// The program is started now that is restarted for these files.
    pub(crate) fn starts(&self) {
        if let Some(h) = self.hub.upgrade()
            && let Some(sub) = h.lock().subs.get_mut(&self.id)
        {
            sub.track.starts();
        }
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        if let Some(h) = self.hub.upgrade() {
            h.lock().subs.remove(&self.id);
            h.poke.notify_one();
        }
    }
}

#[cfg(test)]
#[path = "watch_hub_tests.rs"]
mod tests;
