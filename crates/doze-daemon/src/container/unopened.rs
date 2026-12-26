//! A port of a `port` block that nothing in the container opens. It holds no start, and somebody who connects to it waits
//! for nothing, so it is said of that port wherever a person looks, and once in the daemon's log: a remark, no failure.
//!
//! What does not listen is the engine's to say, and the daemon hears it with the container's phase
//! (`truth::Heard::shut`). Whether it had its time is kept here ([`Time`]); both together are the remark
//! ([`super::ContainerPlanner::unopened`]), which goes out with the snapshot.

use super::main_port::listens;
use super::request::Beside;
use doze_containers_proto::control::ContainerView;
use std::sync::Mutex;

/// The time a container's ports have to listen, from each time it comes up.
#[derive(Debug, Default)]
pub(crate) struct Time(Mutex<Its>);

#[derive(Debug, Default)]
struct Its {
    /// How often it came up.
    ups: u64,
    stage: Stage,
    /// Whether the log has it: once in the daemon's life is enough.
    logged: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// The container is not up.
    #[default]
    Down,
    Running,
    Over,
}

impl Time {
    /// The container is up: which time it is, for the one that waits for the end; `None` when somebody does already.
    pub(super) fn begins(&self) -> Option<u64> {
        let mut its = crate::lock(&self.0);
        if its.stage != Stage::Down {
            return None;
        }
        its.stage = Stage::Running;
        its.ups += 1;
        Some(its.ups)
    }

    /// The container is not up any more.
    pub(super) fn is_down(&self) {
        crate::lock(&self.0).stage = Stage::Down;
    }

    /// Whether the time that began as `up` still runs.
    pub(super) fn runs(&self, up: u64) -> bool {
        let its = crate::lock(&self.0);
        its.stage == Stage::Running && its.ups == up
    }

    /// The time that began as `up` is over; `false` when the container went down meanwhile.
    pub(super) fn ends(&self, up: u64) -> bool {
        let mut its = crate::lock(&self.0);
        let same = its.stage == Stage::Running && its.ups == up;
        if same {
            its.stage = Stage::Over;
        }
        same
    }

    pub(super) fn is_over(&self) -> bool {
        crate::lock(&self.0).stage == Stage::Over
    }

    /// Whether the log is still to say it; asked once.
    pub(super) fn to_log(&self) -> bool {
        !std::mem::replace(&mut crate::lock(&self.0).logged, true)
    }
}

/// Those of `beside` that do not listen in `v`, by their number in the container: none when the engine does not say, and
/// never a UDP one, of which nobody can tell.
pub(super) fn shut(v: &ContainerView, beside: &[Beside]) -> Vec<u16> {
    if v.listening.is_none() {
        return Vec::new();
    }
    let shut = |b: &&Beside| b.protocol.tcp() && !listens(v, b.inside);
    beside.iter().filter(shut).map(|b| b.inside).collect()
}

#[cfg(all(test, unix))]
#[path = "unopened_tests.rs"]
mod tests;
