//! The first moments of a container's program, in which a signal to end is lost. Most images begin with a shell script that
//! makes things right and then becomes the program. The kernel throws away a signal that the first process of a container
//! has no handler for, and the engine, which has sent it, waits out the stop time and then kills what runs by then: a
//! database at work that nobody asked to end.
//!
//! So a stop or a sleep of a container that has only just started is asked for a little later: once its `ready` passes, or
//! it has run for [`HEARS_AFTER`]. One that does not run any more is not waited for.

use super::engine::inspect;
use super::ready::now_ms;
use doze_containers_client::Client;
use doze_containers_proto::control::{ContainerPhase, ContainerView, ReadyState};
use std::time::{Duration, Instant};

/// How long after its start a program hears its signal, for all that is known of it. Less than the three seconds after which
/// a Mac that restarts kills what it asked to end (docs/restart.md).
const HEARS_AFTER: Duration = Duration::from_secs(2);
/// How often it is looked at meanwhile.
const LOOK: Duration = Duration::from_millis(50);

/// What the engine says is probed of a container that names nothing to be ready by: it is so from its first moment.
const NOTHING: &str = "running";

/// Comes back once the container `v` hears a signal to end. At once when it has run for a while, and when the engine does not
/// say: what follows asks it again.
pub(super) fn over(c: &mut Client, v: &ContainerView) {
    let from = Instant::now();
    let mut left = left(v, now_ms());
    while !left.is_zero() && from.elapsed() < HEARS_AFTER {
        std::thread::sleep(left.min(LOOK));
        left = match inspect(c, &v.id) {
            Ok(Some(now)) => self::left(&now, now_ms()),
            _ => return,
        };
    }
}

/// [`over`] for the container `name`, which began at `started`.
pub(super) fn over_since(c: &mut Client, name: &str, started: Option<u64>) {
    if remains(started, now_ms()).is_zero() {
        return;
    }
    if let Ok(Some(v)) = inspect(c, name) {
        over(c, &v);
    }
}

/// How much longer it may not hear a signal, at the most.
fn left(v: &ContainerView, now: u64) -> Duration {
    let ready = |r: &doze_containers_proto::control::ReadyView| {
        r.state == ReadyState::Ready && r.probe != NOTHING
    };
    if v.phase != ContainerPhase::Running || v.ready.as_ref().is_some_and(ready) {
        return Duration::ZERO;
    }
    remains(v.started_ms, now)
}

fn remains(started: Option<u64>, now: u64) -> Duration {
    let ran = started.map(|at| Duration::from_millis(now.saturating_sub(at)));
    ran.map_or(Duration::ZERO, |ran| HEARS_AFTER.saturating_sub(ran))
}

#[cfg(test)]
#[path = "first_moments_tests.rs"]
mod tests;
