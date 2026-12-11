//! A fixture's time: the hub's clock on a fixture home. It starts when the Go fixture hubs were captured ([`epoch`])
//! and runs with the wall clock; a test moves it on with its own time ([`Time::skew`]), and can stop the wall clock's
//! part of it ([`Time::hold`]), which a test's time does not follow and a loaded machine stretches.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime};

/// When the Go fixture hubs were captured (Go's view tests' `epoch`): a fixture's clock starts here and runs, so "up
/// 14m" and "last up 3d ago" read as they did in Go's goldens whenever the shot is taken.
pub(super) fn epoch() -> SystemTime {
    std::time::UNIX_EPOCH + Duration::from_secs(1_791_727_480)
}

/// `held` while the hub's clock follows the wall clock.
const FOLLOWS_WALL: u64 = u64::MAX;

/// The hub's time on a fixture home, shared by the hub's clock and the test that moves it.
#[derive(Clone)]
pub(super) struct Time {
    /// Milliseconds the hub's clock runs ahead of the wall clock.
    skew: Arc<AtomicU64>,
    /// Once a test holds it, the wall clock's part of the hub's time, in nanoseconds; [`FOLLOWS_WALL`] until then.
    held: Arc<AtomicU64>,
}

impl Default for Time {
    fn default() -> Time {
        Time {
            skew: Arc::default(),
            held: Arc::new(AtomicU64::new(FOLLOWS_WALL)),
        }
    }
}

impl Time {
    /// The hub's clock, starting at [`epoch`] now.
    pub(super) fn clock(&self) -> doze_desk::Clock {
        let (t, start) = (self.clone(), Instant::now());
        doze_desk::Clock::from_fn(move || {
            let wall = match t.held.load(Relaxed) {
                FOLLOWS_WALL => start.elapsed(),
                n => Duration::from_nanos(n),
            };
            epoch() + wall + t.ahead()
        })
    }

    fn ahead(&self) -> Duration {
        Duration::from_millis(self.skew.load(Relaxed))
    }

    /// Moves the hub's clock on by `ms`.
    #[cfg(all(test, feature = "capture"))]
    pub(super) fn skew(&self, ms: u64) {
        self.skew.fetch_add(ms, Relaxed);
    }

    /// Stops the hub's clock at `at` (a moment it has passed): from here it moves only by [`Time::skew`].
    #[cfg(all(test, feature = "capture"))]
    pub(super) fn hold(&self, at: SystemTime) {
        let wall = at
            .duration_since(epoch() + self.ahead())
            .unwrap_or_default();
        let nanos = u64::try_from(wall.as_nanos()).unwrap_or(FOLLOWS_WALL - 1);
        self.held.store(nanos, Relaxed);
    }
}
