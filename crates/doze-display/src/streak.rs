//! A failure streak, as every surface says it: failures in a row (crashes and failed starts close together), the
//! cause they keep hitting, and whether doze stopped trying. The daemon counts them (`restart_count`, against
//! `restart_max`); a run that stays up for a minute, or a stop, starts the count over.

use std::time::{Duration, SystemTime};

use crate::model::{Instance, State};

/// How long a run must stay up for its streak to be over (the engine's stability window).
pub const STEADY_AFTER: Duration = Duration::from_secs(60);

/// The words the daemon puts after a cause on a failure's first line; [`cause`] cuts there.
const AFTER_CAUSE: [&str; 5] = [
    "; failed to start ",
    "; gave up after ",
    "; restarting (",
    "; doze stopped trying",
    "; its env_file change",
];

/// It failed more times in a row than its budget, and doze stopped trying: nothing automatic starts it again until a
/// person does or its config changes.
#[must_use]
pub fn gave_up(v: &Instance) -> bool {
    v.state == State::Failed && v.restart_max > 0 && v.restart_count > v.restart_max
}

/// Where a failing instance is in its streak: "try 3 of 5", or "gave up after 6 in a row" once doze stopped trying.
#[must_use]
pub fn tries(v: &Instance) -> String {
    if gave_up(v) {
        format!("gave up after {} in a row", v.restart_count)
    } else {
        format!("try {} of {}", v.restart_count, v.restart_max)
    }
}

/// It is in a failure streak at `now`: it failed lately and has not stayed up for [`STEADY_AFTER`] since.
#[must_use]
pub fn in_streak(v: &Instance, now: SystemTime) -> bool {
    if v.restart_count == 0 {
        return false;
    }
    let up = matches!(v.state, State::Active | State::Idle);
    let steady = v
        .started_at
        .and_then(|t| now.duration_since(t).ok())
        .is_some_and(|d| d >= STEADY_AFTER);
    !(up && steady)
}

/// The cause on a failure's first line, without what the daemon said after it (the count, the brake).
#[must_use]
pub fn cause(last_error: &str) -> &str {
    let first = crate::note::first_line(last_error);
    let cut = AFTER_CAUSE
        .iter()
        .filter_map(|w| first.find(w))
        .min()
        .unwrap_or(first.len());
    first.get(..cut).unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(state: State, count: u32, max: u32) -> Instance {
        Instance {
            state,
            restart_count: count,
            restart_max: max,
            ..Instance::default()
        }
    }

    #[test]
    fn a_streak_as_the_daemon_counts_it() {
        let now = SystemTime::now();
        assert!(gave_up(&v(State::Failed, 6, 5)));
        assert!(
            !gave_up(&v(State::Failed, 5, 5)),
            "the last try is still a try"
        );
        assert!(!gave_up(&v(State::Crashing, 6, 5)));
        assert!(
            !gave_up(&v(State::Failed, 1, 0)),
            "no budget said: no brake"
        );
        assert!(in_streak(&v(State::Failed, 1, 5), now));
        assert_eq!(tries(&v(State::Failed, 6, 5)), "gave up after 6 in a row");
        assert_eq!(tries(&v(State::Crashing, 2, 5)), "try 2 of 5");
        assert!(!in_streak(&v(State::Failed, 0, 0), now));
        let mut up = v(State::Active, 3, 0);
        up.started_at = Some(now - Duration::from_secs(5));
        assert!(in_streak(&up, now), "up for a moment between failures");
        up.started_at = Some(now - STEADY_AFTER);
        assert!(!in_streak(&up, now), "up for a minute: over");
    }

    #[test]
    fn the_cause_without_the_count() {
        let braked = "127.0.0.1:8025 is held by post's mail; failed to start 6 times in a row; doze stopped trying; restart it once that is fixed\nlog";
        assert_eq!(cause(braked), "127.0.0.1:8025 is held by post's mail");
        assert_eq!(
            cause(
                "exited with status 3; gave up after 5 restarts; doze stopped trying; restart it once that is fixed"
            ),
            "exited with status 3"
        );
        assert_eq!(
            cause("exited with status 1; restarting (2/5) in 2s"),
            "exited with status 1"
        );
        assert_eq!(cause("boom\nmore"), "boom");
        assert_eq!(cause(""), "");
    }
}
