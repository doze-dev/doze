use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::Error;

/// What the engine does when a container exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RestartPolicy {
    /// Never restart (`no`, or nothing).
    #[default]
    No,
    /// Always restart; after a manual stop, only when the engine itself starts again.
    Always,
    /// As `Always`, but a container the user stopped stays stopped across an engine restart too.
    UnlessStopped,
    /// Restart after a non-zero exit, at most `max_retries` times (0 is no limit).
    OnFailure {
        /// The most restarts; 0 is no limit.
        max_retries: u32,
    },
}

/// Reads `--restart`: `no`, `always`, `unless-stopped`, `on-failure`, `on-failure:5`.
///
/// # Errors
/// An unknown policy, a count that is not a number or is negative, or a count on a policy that takes none; in the
/// wording of Docker's client and daemon.
pub fn parse_restart_policy(text: &str) -> Result<RestartPolicy, Error> {
    const HEAD: &str = "invalid restart policy";
    let (name, count) = match text.split_once(':') {
        Some(("", _)) => {
            return Err(Error::invalid(format!(
                "{HEAD} format: no policy provided before colon"
            )));
        }
        Some((name, count)) => (name, count),
        None => (text, ""),
    };
    let count: i64 = if count.is_empty() {
        0
    } else {
        count.parse().map_err(|_| {
            Error::invalid(format!(
                "{HEAD} format: maximum retry count must be an integer"
            ))
        })?
    };
    let plain = |policy| match count {
        0 => Ok(policy),
        n if n < 0 => Err(Error::invalid(format!(
            "{HEAD}: maximum retry count can only be used with 'on-failure' and cannot be negative"
        ))),
        _ => Err(Error::invalid(format!(
            "{HEAD}: maximum retry count can only be used with 'on-failure'"
        ))),
    };
    match name {
        "" => Ok(RestartPolicy::No),
        "no" => plain(RestartPolicy::No),
        "always" => plain(RestartPolicy::Always),
        "unless-stopped" => plain(RestartPolicy::UnlessStopped),
        "on-failure" => u32::try_from(count)
            .map(|max_retries| RestartPolicy::OnFailure { max_retries })
            .map_err(|_| Error::invalid(format!("{HEAD}: maximum retry count cannot be negative"))),
        other => Err(Error::invalid(format!(
            "{HEAD}: unknown policy '{}'; use one of 'no', 'always', 'on-failure', or 'unless-stopped'",
            crate::signal::clip(other)
        ))),
    }
}

/// The answer to "the container exited; now what?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartDecision {
    /// Start it again after waiting this long.
    RestartAfter(Duration),
    /// Leave it stopped.
    StayStopped,
}

/// One exit of the container, as the restart logic sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exit {
    /// The exit code.
    pub code: i32,
    /// How long the container ran before it exited.
    pub ran_for: Duration,
    /// Whether the user stopped or killed it (`docker stop`, `docker kill`).
    pub user_stopped: bool,
}

const FIRST_DELAY: Duration = Duration::from_millis(100);
const MAX_DELAY: Duration = Duration::from_secs(60);
const RESET_AFTER: Duration = Duration::from_secs(10);

/// The memory of Moby's restart manager for one container: the current back-off and how many restarts it has made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RestartState {
    delay: Duration,
    restarts: u32,
}

impl RestartState {
    /// A container that has not been restarted yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many times the policy has restarted the container.
    #[must_use]
    pub fn restarts(&self) -> u32 {
        self.restarts
    }

    /// Decides what follows an exit, with Moby's back-off: 100 ms, doubling on each exit up to one minute, and back
    /// to 100 ms after a run of 10 seconds or more. A container the user stopped is never restarted here.
    pub fn on_exit(&mut self, policy: RestartPolicy, exit: Exit) -> RestartDecision {
        if policy == RestartPolicy::No {
            return RestartDecision::StayStopped;
        }
        if exit.ran_for >= RESET_AFTER {
            self.delay = Duration::ZERO;
        }
        self.delay = if self.delay.is_zero() {
            FIRST_DELAY
        } else {
            self.delay.saturating_mul(2).min(MAX_DELAY)
        };
        let restart = !exit.user_stopped
            && match policy {
                RestartPolicy::No => false,
                RestartPolicy::Always | RestartPolicy::UnlessStopped => true,
                RestartPolicy::OnFailure { max_retries } => {
                    exit.code != 0 && (max_retries == 0 || self.restarts < max_retries)
                }
            };
        if !restart {
            return RestartDecision::StayStopped;
        }
        self.restarts = self.restarts.saturating_add(1);
        RestartDecision::RestartAfter(self.delay)
    }
}

/// Whether a stopped container is started when the engine itself starts, given how it last ended: `always` yes,
/// `unless-stopped` unless the user stopped it, `on-failure` if it failed, `no` never.
#[must_use]
pub fn starts_with_engine(policy: RestartPolicy, last_exit_code: i32, user_stopped: bool) -> bool {
    match policy {
        RestartPolicy::No => false,
        RestartPolicy::Always => true,
        RestartPolicy::UnlessStopped => !user_stopped,
        RestartPolicy::OnFailure { .. } => last_exit_code != 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exit(code: i32, secs: u64) -> Exit {
        Exit {
            code,
            ran_for: Duration::from_secs(secs),
            user_stopped: false,
        }
    }

    #[test]
    fn parses_the_four_policies() {
        assert_eq!(parse_restart_policy("").unwrap(), RestartPolicy::No);
        assert_eq!(parse_restart_policy("no").unwrap(), RestartPolicy::No);
        assert_eq!(
            parse_restart_policy("always").unwrap(),
            RestartPolicy::Always
        );
        assert_eq!(
            parse_restart_policy("unless-stopped").unwrap(),
            RestartPolicy::UnlessStopped
        );
        assert_eq!(
            parse_restart_policy("on-failure").unwrap(),
            RestartPolicy::OnFailure { max_retries: 0 }
        );
        assert_eq!(
            parse_restart_policy("on-failure:5").unwrap(),
            RestartPolicy::OnFailure { max_retries: 5 }
        );
    }

    #[test]
    fn parse_errors_are_dockers() {
        for (text, want) in [
            (
                ":3",
                "invalid restart policy format: no policy provided before colon",
            ),
            (
                "on-failure:x",
                "invalid restart policy format: maximum retry count must be an integer",
            ),
            (
                "always:3",
                "invalid restart policy: maximum retry count can only be used with 'on-failure'",
            ),
            (
                "no:-1",
                "invalid restart policy: maximum retry count can only be used with 'on-failure' and cannot be negative",
            ),
            (
                "on-failure:-2",
                "invalid restart policy: maximum retry count cannot be negative",
            ),
            (
                "sometimes",
                "invalid restart policy: unknown policy 'sometimes'; use one of 'no', 'always', 'on-failure', or 'unless-stopped'",
            ),
        ] {
            assert_eq!(parse_restart_policy(text).unwrap_err().to_string(), want);
        }
    }

    #[test]
    fn backoff_doubles_caps_and_resets() {
        let mut state = RestartState::new();
        let mut delays = Vec::new();
        for _ in 0..12 {
            match state.on_exit(RestartPolicy::Always, exit(1, 0)) {
                RestartDecision::RestartAfter(d) => delays.push(d.as_millis()),
                RestartDecision::StayStopped => panic!("always restarts"),
            }
        }
        assert_eq!(
            delays,
            [
                100, 200, 400, 800, 1600, 3200, 6400, 12800, 25600, 51200, 60000, 60000
            ]
        );
        let after_long_run = state.on_exit(RestartPolicy::Always, exit(0, 10));
        assert_eq!(
            after_long_run,
            RestartDecision::RestartAfter(Duration::from_millis(100))
        );
        assert_eq!(state.restarts(), 13);
    }

    #[test]
    fn on_failure_counts_and_ignores_success() {
        let policy = RestartPolicy::OnFailure { max_retries: 2 };
        let mut state = RestartState::new();
        assert_eq!(
            state.on_exit(policy, exit(0, 0)),
            RestartDecision::StayStopped
        );
        assert!(matches!(
            state.on_exit(policy, exit(1, 0)),
            RestartDecision::RestartAfter(_)
        ));
        assert!(matches!(
            state.on_exit(policy, exit(137, 0)),
            RestartDecision::RestartAfter(_)
        ));
        assert_eq!(
            state.on_exit(policy, exit(1, 0)),
            RestartDecision::StayStopped
        );
        assert_eq!(state.restarts(), 2);
    }

    #[test]
    fn a_user_stop_sticks_and_no_never_restarts() {
        let stopped = Exit {
            code: 137,
            ran_for: Duration::ZERO,
            user_stopped: true,
        };
        for policy in [
            RestartPolicy::Always,
            RestartPolicy::UnlessStopped,
            RestartPolicy::OnFailure { max_retries: 0 },
        ] {
            assert_eq!(
                RestartState::new().on_exit(policy, stopped),
                RestartDecision::StayStopped
            );
        }
        assert_eq!(
            RestartState::new().on_exit(RestartPolicy::No, exit(1, 0)),
            RestartDecision::StayStopped
        );
        assert!(starts_with_engine(RestartPolicy::Always, 0, true));
        assert!(!starts_with_engine(RestartPolicy::UnlessStopped, 0, true));
        assert!(starts_with_engine(RestartPolicy::UnlessStopped, 0, false));
        assert!(starts_with_engine(
            RestartPolicy::OnFailure { max_retries: 1 },
            2,
            false
        ));
        assert!(!starts_with_engine(RestartPolicy::No, 2, false));
    }
}
