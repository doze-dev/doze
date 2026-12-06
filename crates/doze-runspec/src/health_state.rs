use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::health::{HealthConfig, go_duration};

/// What `docker inspect` shows under `State.Health.Status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HealthStatus {
    /// No probe has passed yet and the failures so far do not count against it.
    Starting,
    /// The last probe passed.
    Healthy,
    /// `retries` probes in a row failed.
    Unhealthy,
}

impl HealthStatus {
    /// Docker's word for the status.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Healthy => "healthy",
            Self::Unhealthy => "unhealthy",
        }
    }
}

/// One finished probe, as kept in the health log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeResult {
    /// When the probe started, on the injected clock.
    pub start: Duration,
    /// When it ended.
    pub end: Duration,
    /// 0 is healthy; anything else is a failure. -1 is a probe that could not run or timed out.
    pub exit_code: i32,
    /// What it printed, cut to [`MAX_OUTPUT_BYTES`] with `...` after a cut.
    pub output: String,
}

/// The most bytes of a probe's output that are kept.
pub const MAX_OUTPUT_BYTES: usize = 4096;
/// The most probe results that are kept.
pub const MAX_LOG_ENTRIES: usize = 5;

impl ProbeResult {
    /// A result from a probe that ran to its end. Output past the limit is dropped and marked with `...`.
    #[must_use]
    pub fn finished(start: Duration, end: Duration, exit_code: i32, output: &[u8]) -> Self {
        let kept = output.get(..MAX_OUTPUT_BYTES).unwrap_or(output);
        let mut text = String::from_utf8_lossy(kept).into_owned();
        if kept.len() < output.len() {
            text.push_str("...");
        }
        Self {
            start,
            end,
            exit_code,
            output: text,
        }
    }

    /// The result Docker records for a probe that ran past its timeout, with whatever it had printed by then.
    #[must_use]
    pub fn timed_out(start: Duration, end: Duration, timeout: Duration, output: &[u8]) -> Self {
        let mut result = Self::finished(start, end, -1, output);
        let head = format!("Health check exceeded timeout ({})", go_duration(timeout));
        result.output = if result.output.is_empty() {
            head
        } else {
            format!("{head}: {}", result.output)
        };
        result
    }
}

/// Something to put on the events stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthEvent {
    /// A probe's exec was created; carries the command line.
    ExecCreate(String),
    /// A probe's exec started.
    ExecStart(String),
    /// A probe's exec ended with this exit code.
    ExecDie(i32),
    /// The status changed to this. Never emitted when a probe leaves the status as it was.
    Status(HealthStatus),
}

impl HealthEvent {
    /// The event's `Action`, as Docker spells it: `exec_create: <cmd>`, `exec_die`, `health_status: healthy`.
    #[must_use]
    pub fn action(&self) -> String {
        match self {
            Self::ExecCreate(cmd) => format!("exec_create: {cmd}"),
            Self::ExecStart(cmd) => format!("exec_start: {cmd}"),
            Self::ExecDie(_) => "exec_die".to_owned(),
            Self::Status(status) => format!("health_status: {}", status.as_str()),
        }
    }
}

/// The health of one running container: Moby's state machine, with time passed in by the caller.
///
/// Every time here is a reading of one monotonic clock that the caller owns, as a [`Duration`] since any fixed point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    config: HealthConfig,
    started_at: Duration,
    status: HealthStatus,
    failing_streak: u32,
    log: Vec<ProbeResult>,
}

impl Health {
    /// The health of a container that started at `started_at`: `starting`, with an empty log.
    #[must_use]
    pub fn new(config: HealthConfig, started_at: Duration) -> Self {
        Self {
            config,
            started_at,
            status: HealthStatus::Starting,
            failing_streak: 0,
            log: Vec::new(),
        }
    }

    /// The current status.
    #[must_use]
    pub fn status(&self) -> HealthStatus {
        self.status
    }

    /// How many probes in a row have failed and counted.
    #[must_use]
    pub fn failing_streak(&self) -> u32 {
        self.failing_streak
    }

    /// The last results, oldest first, at most [`MAX_LOG_ENTRIES`].
    #[must_use]
    pub fn log(&self) -> &[ProbeResult] {
        &self.log
    }

    /// The configuration this runs with.
    #[must_use]
    pub fn config(&self) -> &HealthConfig {
        &self.config
    }

    /// How long to wait at `now` before the next probe: the start interval while the container is `starting` and
    /// inside its start period, the interval otherwise.
    #[must_use]
    pub fn next_probe_in(&self, now: Duration) -> Duration {
        let in_start_period = now.saturating_sub(self.started_at) < self.config.start_period;
        if in_start_period && self.status == HealthStatus::Starting {
            self.config.start_interval
        } else {
            self.config.interval
        }
    }

    /// The events for a probe that is about to run.
    #[must_use]
    pub fn probe_started(&self) -> Vec<HealthEvent> {
        let command = self.config.argv.join(" ");
        vec![
            HealthEvent::ExecCreate(command.clone()),
            HealthEvent::ExecStart(command),
        ]
    }

    /// Records a finished probe and returns the events to emit: always `exec_die`, and `health_status` only if the
    /// status changed.
    ///
    /// A pass makes the container healthy and clears the streak. A failure counts unless the container is still
    /// `starting` and the probe began inside the start period; `retries` counted failures in a row make it unhealthy.
    pub fn probe_finished(&mut self, result: ProbeResult) -> Vec<HealthEvent> {
        let before = self.status;
        let mut events = vec![HealthEvent::ExecDie(result.exit_code)];
        if result.exit_code == 0 {
            self.failing_streak = 0;
            self.status = HealthStatus::Healthy;
        } else {
            let since_start = result.start.saturating_sub(self.started_at);
            let forgiven =
                self.status == HealthStatus::Starting && since_start < self.config.start_period;
            if !forgiven {
                self.failing_streak = self.failing_streak.saturating_add(1);
                if self.failing_streak >= self.config.retries {
                    self.status = HealthStatus::Unhealthy;
                }
            }
        }
        if self.log.len() >= MAX_LOG_ENTRIES {
            let excess = self.log.len() + 1 - MAX_LOG_ENTRIES;
            self.log.drain(..excess);
        }
        self.log.push(result);
        if self.status != before {
            events.push(HealthEvent::Status(self.status));
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(start_period: u64) -> HealthConfig {
        HealthConfig {
            argv: vec!["curl".into(), "-f".into(), "localhost".into()],
            interval: Duration::from_secs(30),
            timeout: Duration::from_secs(30),
            start_period: Duration::from_secs(start_period),
            start_interval: Duration::from_secs(5),
            retries: 3,
        }
    }

    fn probe(at: u64, exit_code: i32) -> ProbeResult {
        ProbeResult::finished(
            Duration::from_secs(at),
            Duration::from_secs(at + 1),
            exit_code,
            b"out",
        )
    }

    fn statuses(events: &[HealthEvent]) -> Vec<String> {
        events
            .iter()
            .filter(|e| matches!(e, HealthEvent::Status(_)))
            .map(HealthEvent::action)
            .collect()
    }

    #[test]
    fn healthy_is_announced_once() {
        let mut health = Health::new(config(0), Duration::ZERO);
        assert_eq!(
            health.probe_started()[0].action(),
            "exec_create: curl -f localhost"
        );
        let first = health.probe_finished(probe(30, 0));
        assert_eq!(first[0], HealthEvent::ExecDie(0));
        assert_eq!(statuses(&first), ["health_status: healthy"]);
        assert!(statuses(&health.probe_finished(probe(60, 0))).is_empty());
        assert_eq!(health.status(), HealthStatus::Healthy);
    }

    #[test]
    fn three_failures_make_it_unhealthy_and_a_pass_recovers() {
        let mut health = Health::new(config(0), Duration::ZERO);
        assert!(statuses(&health.probe_finished(probe(30, 1))).is_empty());
        assert!(statuses(&health.probe_finished(probe(60, 2))).is_empty());
        assert_eq!(health.status(), HealthStatus::Starting);
        assert_eq!(
            statuses(&health.probe_finished(probe(90, 1))),
            ["health_status: unhealthy"]
        );
        assert_eq!(health.failing_streak(), 3);
        assert!(statuses(&health.probe_finished(probe(120, 1))).is_empty());
        assert_eq!(
            statuses(&health.probe_finished(probe(150, 0))),
            ["health_status: healthy"]
        );
        assert_eq!(health.failing_streak(), 0);
    }

    #[test]
    fn failures_in_the_start_period_do_not_count() {
        let mut health = Health::new(config(60), Duration::from_secs(100));
        assert_eq!(
            health.next_probe_in(Duration::from_secs(101)),
            Duration::from_secs(5)
        );
        for at in [105, 110, 115, 120] {
            health.probe_finished(probe(at, 1));
        }
        assert_eq!(
            (health.status(), health.failing_streak()),
            (HealthStatus::Starting, 0)
        );
        assert_eq!(
            health.next_probe_in(Duration::from_secs(160)),
            Duration::from_secs(30)
        );
        health.probe_finished(probe(160, 1));
        assert_eq!(health.failing_streak(), 1);
        health.probe_finished(probe(165, 0));
        assert_eq!(
            health.next_probe_in(Duration::from_secs(120)),
            Duration::from_secs(30)
        );
    }

    #[test]
    fn the_log_keeps_five_and_cuts_output() {
        let mut health = Health::new(config(0), Duration::ZERO);
        for at in 0..8 {
            health.probe_finished(probe(at, 0));
        }
        assert_eq!(health.log().len(), 5);
        assert_eq!(health.log()[0].start, Duration::from_secs(3));
        let long = ProbeResult::finished(Duration::ZERO, Duration::ZERO, 0, &[b'a'; 5000]);
        assert_eq!(long.output.len(), 4099);
        assert!(long.output.ends_with("a..."));
        let late =
            ProbeResult::timed_out(Duration::ZERO, Duration::ZERO, Duration::from_secs(30), b"");
        assert_eq!(
            (late.exit_code, late.output.as_str()),
            (-1, "Health check exceeded timeout (30s)")
        );
    }
}
