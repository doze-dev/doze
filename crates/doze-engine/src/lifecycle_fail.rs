//! Failures and their brakes: an exit by itself (restarted, or given up on), a start that failed, and the streak they
//! make together. Every failure close to the one before it ([`STREAK_GAP`]) counts in `restart_count`; a run that
//! stayed up for [`STABILITY_WINDOW`] or a stop starts the count over. Between failed starts an automatic wake waits
//! out a doubling backoff, and past the budget nothing automatic starts it again (the brake): a connection or a
//! dependant is refused with why, and only a person lets it go (a command, a watched file, a stop).

use super::{AfterExit, Exit, Now, Slot, Table};
use crate::error::Error;
use crate::restart::{Restart, STABILITY_WINDOW, STREAK_GAP, backoff_for};
use crate::spoken;
use crate::state::State;
use std::time::Duration;

/// How a failed start ended up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterFail {
    /// Failed; an automatic wake before `retry_in` has passed is refused. This is failure `attempt` of `max` allowed.
    Wait {
        retry_in: Duration,
        attempt: u32,
        max: u32,
    },
    /// Past the budget: failed, and braked.
    Braked { max: u32 },
}

/// After a blocked start, how long an automatic wake is answered with the reason before the next one looks again.
pub const BLOCKED_RECHECK: Duration = Duration::from_secs(5);

/// The words that end a braked instance's first line: what doze stopped doing and what lets it go.
pub const BRAKED: &str = "doze stopped trying; restart it once that is fixed";

impl Table {
    /// It exited by itself: reaped, then restarted, given up on (and braked), or failed, as Go's crash watcher
    /// decided.
    pub fn exited(&mut self, name: &str, exit: Exit<'_>, now: Now) -> AfterExit {
        let uptime = self
            .slots
            .get(name)
            .and_then(|s| s.started)
            .map(|t| now.mono.saturating_duration_since(t));
        self.mark_reaped(name);
        if exit.shutting_down {
            return AfterExit::Stays;
        }
        if let Some(r) = exit.restart.filter(|r| r.active() && r.wants(exit.success)) {
            return self.crashed(name, exit.text, r, uptime, now);
        }
        if exit.supervised {
            if exit.success {
                self.set_error(name, "exited with status 0 and was not restarted");
            } else {
                self.mark_failed(name, &format!("{}; not restarted", exit.text));
            }
        } else {
            self.mark_failed(
                name,
                "exited unexpectedly; it wakes again on the next connection",
            );
        }
        AfterExit::Stays
    }

    fn crashed(
        &mut self,
        name: &str,
        text: &str,
        r: Restart,
        uptime: Option<Duration>,
        now: Now,
    ) -> AfterExit {
        let attempt = count_failure(self.slot(name), uptime, now);
        if attempt > r.max_retries {
            let msg = format!("{text}; gave up after {} restarts", r.max_retries);
            self.brake(name, &msg, r.max_retries);
            return AfterExit::GaveUp { max: r.max_retries };
        }
        let delay = backoff_for(r.backoff, attempt);
        let s = self.slot(name);
        s.view.state = State::Crashing;
        s.view.restart_max = r.max_retries;
        s.next_restart = Some(now.mono + delay);
        // Its restart is the next try: a connection meanwhile waits for it rather than starting it early.
        s.retry_after = s.next_restart;
        s.view.last_error = format!(
            "{text}; restarting ({attempt}/{}) in {}",
            r.max_retries,
            spoken::duration(delay)
        );
        AfterExit::Restart {
            delay,
            attempt,
            max: r.max_retries,
        }
    }

    /// A start failed before it was ready (`msg` says why): failed, one more in the streak. Under `budget`'s limit an
    /// automatic wake waits out its backoff; past it the instance is braked.
    pub fn start_failed(&mut self, name: &str, msg: &str, budget: Restart, now: Now) -> AfterFail {
        self.slot(name).blocked = None;
        let attempt = count_failure(self.slot(name), None, now);
        let max = budget.max_retries;
        if attempt > max {
            let first = format!("failed to start {attempt} times in a row");
            self.brake(name, &with_first_line(msg, &first), max);
            return AfterFail::Braked { max };
        }
        let retry_in = backoff_for(budget.backoff, attempt);
        self.mark_failed(name, msg);
        let s = self.slot(name);
        s.view.restart_max = max;
        s.retry_after = Some(now.mono + retry_in);
        s.next_restart = s.retry_after;
        AfterFail::Wait {
            retry_in,
            attempt,
            max,
        }
    }

    /// A start that could not begin: something outside doze it needs is missing (`why` says what, and the fix). It is
    /// failed with that, but nothing ran, so nothing is looping: it is not one more in the streak (no count, no brake),
    /// and an automatic wake within [`BLOCKED_RECHECK`] is answered with the reason before the next one looks again.
    /// Whether the words are new since it last ran (the journal says them once).
    pub fn blocked(&mut self, name: &str, why: &Error, now: Now) -> bool {
        self.mark_failed(name, &why.to_string());
        let s = self.slot(name);
        s.retry_after = Some(now.mono + BLOCKED_RECHECK);
        let new = s.blocked.as_ref() != Some(why);
        s.blocked = Some(why.clone());
        new
    }

    /// [`crate::machine::Machine::failed_besides`].
    pub(crate) fn failed_besides(&mut self, name: &str, starts: &str, more: Option<&str>) {
        let s = self.slot(name);
        if s.view.state != State::Failed && s.view.state != State::Crashing {
            return;
        }
        let (first, rest) = match s.view.last_error.split_once('\n') {
            Some((first, rest)) => (first, format!("\n{rest}")),
            None => (s.view.last_error.as_str(), String::new()),
        };
        let first = first.split(&format!("; {starts}")).next().unwrap_or(first);
        let why = format!("{first}{rest}");
        s.view.last_error = more.map_or(why.clone(), |more| with_first_line(&why, more));
    }

    /// Why an automatic wake of `name` is refused now, if it is: braked, or still waiting out a failed start's backoff.
    /// After one that was blocked it is the same kind of failure: whoever needs it is blocked too, and has not failed.
    pub fn held_back(&self, name: &str, now: Now) -> Option<Error> {
        let s = self.slots.get(name)?;
        let first = s.view.last_error.split('\n').next().unwrap_or_default();
        if s.braked {
            return Some(Error::Failed(format!(
                "{name} is not started again by itself: {first}. `doze restart {name}` tries again"
            )));
        }
        let wait = s
            .retry_after?
            .checked_duration_since(now.mono)
            .filter(|d| !d.is_zero())?;
        let failed = match s.view.restart_count {
            0 | 1 => "failed".to_owned(),
            n => format!("failed {n} times in a row"),
        };
        let words = format!(
            "{name} {failed}; the next try is in {} (`doze restart {name}` tries now): {first}",
            spoken::duration(round_up(wait))
        );
        Some(match &s.blocked {
            Some(why) => why.clone().passed_on(words),
            None => Error::Failed(words),
        })
    }

    /// A person asked for it (a command, a watched file changed): the brake and the backoff are let go. The count
    /// stays, so a start that fails again is braked at once; a stop or a run that stays up starts it over.
    pub fn let_go(&mut self, name: &str) {
        let held = self
            .slots
            .get(name)
            .is_some_and(|s| s.braked || s.retry_after.is_some());
        if held {
            let s = self.slot(name);
            s.braked = false;
            s.retry_after = None;
        }
    }

    /// Whether `name` is braked.
    pub fn braked(&self, name: &str) -> bool {
        self.slots.get(name).is_some_and(|s| s.braked)
    }

    /// Failed with `msg` (its first line ends with [`BRAKED`]), and nothing automatic starts it again.
    fn brake(&mut self, name: &str, msg: &str, max: u32) {
        self.mark_failed(name, &with_first_line(msg, BRAKED));
        let s = self.slot(name);
        s.braked = true;
        s.retry_after = None;
        s.view.restart_max = max;
    }
}

/// One more failure in the streak; it starts over when the last was long ago or the run before this one stayed up.
fn count_failure(s: &mut Slot, uptime: Option<Duration>, now: Now) -> u32 {
    let stale = s
        .last_fail
        .is_none_or(|t| now.mono.saturating_duration_since(t) >= STREAK_GAP);
    if stale || uptime.is_some_and(|u| u >= STABILITY_WINDOW) {
        s.view.restart_count = 0;
    }
    s.last_fail = Some(now.mono);
    s.view.restart_count = s.view.restart_count.saturating_add(1);
    s.view.restart_count
}

/// `msg` with `; <more>` at the end of its first line (the line every surface shows), the rest kept below.
fn with_first_line(msg: &str, more: &str) -> String {
    match msg.split_once('\n') {
        Some((first, rest)) => format!("{first}; {more}\n{rest}"),
        None if msg.is_empty() => more.to_owned(),
        None => format!("{msg}; {more}"),
    }
}

/// A wait as a person reads it: whole seconds, rounded up (never "0s" while there is still a wait).
fn round_up(d: Duration) -> Duration {
    let s = d.as_secs() + u64::from(d.subsec_nanos() > 0);
    Duration::from_secs(s.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_line_carries_the_more() {
        assert_eq!(with_first_line("a\nb\nc", "x"), "a; x\nb\nc");
        assert_eq!(with_first_line("a", "x"), "a; x");
        assert_eq!(with_first_line("", "x"), "x");
        assert_eq!(
            round_up(Duration::from_millis(1200)),
            Duration::from_secs(2)
        );
        assert_eq!(round_up(Duration::ZERO), Duration::from_secs(1));
    }
}
