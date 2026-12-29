//! Noticing that files changed, for `watch` on an app and for the inputs of the tasks it waits for. The system says when
//! something happened under the folders that matter ([`doze_os::notice`]); while it says nothing, nothing runs. What it
//! says is only a reason to look: a look lists what the globs match and compares each file's size and modification time
//! with the last look, so something told twice, late, or for a file that ended up as it was, is no change.
//!
//! A change is reported once nothing has been told for `SETTLE`, so a save that writes twice, one that writes a new
//! file and renames it over the old, or a checkout that touches hundreds of files, is one change.
//!
//! Where the system does not tell (a network's disk, Linux without a watch left to give, Windows), the files are looked
//! at every `INTERVAL` while an app that is watched is awake, and `QUIET_STRIDE` times less often after a minute with
//! nothing changed. A change is then reported by the first look that finds no further one.
//!
//! An engine looks at all its instances' files in one `Hub`: ten watched apps have one stream and one look, and a
//! folder they share is listed once.

use doze_order::Order;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// How long nothing may happen to the files before what happened to them is one change. Longer than the system gathers
/// changes before it tells of them, and shorter than anybody waits.
const SETTLE: Duration = Duration::from_millis(120);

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

/// Every matched file and its size and modification time.
type Snapshot = BTreeMap<PathBuf, (u64, Option<SystemTime>)>;

/// The first of the paths that differ between two looks: changed, added or gone.
fn changed(prev: &Snapshot, cur: &Snapshot) -> Option<PathBuf> {
    let mut out: Vec<&PathBuf> = cur
        .iter()
        .filter(|(p, sig)| prev.get(*p) != Some(sig))
        .map(|(p, _)| p)
        .collect();
    out.extend(prev.keys().filter(|p| !cur.contains_key(*p)));
    out.order();
    out.first().map(|p| (*p).clone())
}

/// One watcher's memory between looks: what it saw last, the first path of a change still settling, when the files
/// last moved.
#[derive(Debug)]
struct Tracker {
    prev: Option<Snapshot>,
    pending: Option<PathBuf>,
    last_change: tokio::time::Instant,
}

impl Tracker {
    fn new(now: tokio::time::Instant) -> Tracker {
        Tracker {
            prev: None,
            pending: None,
            last_change: now,
        }
    }

    /// Takes in a look: the first is the baseline; a difference starts a change, or belongs to the one that is settling,
    /// whose first path is kept. Whether there was one.
    fn look(&mut self, cur: Snapshot, now: tokio::time::Instant) -> bool {
        let first = self.prev.as_ref().and_then(|prev| changed(prev, &cur));
        self.prev = Some(cur);
        let Some(path) = first else {
            return false;
        };
        self.pending.get_or_insert(path);
        self.last_change = now;
        true
    }

    /// The wait before its next look, where the files have to be looked at.
    fn gap(&self, now: tokio::time::Instant) -> Duration {
        next_gap(
            now.saturating_duration_since(self.last_change),
            self.pending.is_some(),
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
