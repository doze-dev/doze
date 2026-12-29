//! Which run of a container its first start is, and what doze sees of that run. Only that run can finish the first start
//! (`unfinished.rs`): another one, that a person began with `docker start`, finds the files of the first and is ready at once,
//! on a part of a set-up.
//!
//! | What is seen                                              | What is noted                                       |
//! |-----------------------------------------------------------|-----------------------------------------------------|
//! | the container runs for the first time                     | which run that is                                   |
//! | that run is ready                                         | finished                                            |
//! | that run answered a client that came to doze's address    | finished: its data may be in it, whatever `ready` says |
//! | it is not ready in its time                               | that doze may miss it                               |
//! | it is another run that is ready, or answers               | nothing                                             |
//! | doze's daemon was killed meanwhile, and that run is ready | finished                                            |
//! | the same, and it is at work still                         | it is waited for, [`LEFT_WAITS`] at most            |
//! | the same, and it has ended, or takes longer               | that doze may have missed it                        |

use super::unfinished::{self, Mark};
use super::{ContainerPlanner, engine};
use doze_containers_proto::control::{ContainerPhase, ContainerView, ReadyState};
use doze_engine::leftovers::SAY_EVERY;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Why doze may miss that a first start was finished.
const LATE: &str = "its ready check did not pass in time";
const ALONE: &str = "doze's daemon was killed while it ran";
pub(super) const OUTSIDE: &str = "it was started without doze too";

/// How long a first start that a killed daemon left at work is waited for before it is stopped.
pub(crate) const LEFT_WAITS: Duration = Duration::from_secs(120);
/// How often it is looked at meanwhile.
const LOOKS: Duration = Duration::from_millis(250);
/// The waits between two looks at one that has not begun to run: the first, doubled up to the other.
const AGAIN: Duration = Duration::from_millis(5);
const AGAIN_MAX: Duration = Duration::from_millis(100);

/// What this daemon has seen of a first start.
#[derive(Debug, Default)]
pub(super) struct Began {
    /// This daemon began it, and nobody knows yet which run that is.
    here: AtomicBool,
    /// It may not be finished: a client that is answered finishes it.
    open: AtomicBool,
}

impl Began {
    /// A program is about to be started on volumes that are noted so; `new`: nothing was started on them before.
    pub(super) fn begins(&self, marks: &[Mark], new: bool) {
        let sets_up = unfinished::sets_up(marks);
        self.here.store(sets_up && new, Ordering::Relaxed);
        self.open.store(sets_up, Ordering::Relaxed);
    }

    pub(super) fn is_here(&self) -> bool {
        self.here.load(Ordering::Relaxed)
    }

    /// Nothing is owed any more: the run is noted, or over.
    pub(super) fn is_noted(&self) {
        self.here.store(false, Ordering::Relaxed);
    }
}

/// Which run of its container `v` shows; empty: it never ran.
pub(super) fn run_of(v: &ContainerView) -> String {
    let started = v.started_ms.map(|at| format!("{}/{at}", v.id));
    started.unwrap_or_default()
}

fn is_ready(v: &ContainerView) -> bool {
    let ready = v.ready.as_ref();
    ready.is_some_and(|r| r.state == ReadyState::Ready)
}

impl ContainerPlanner {
    /// Notes which run its first start is, once the container runs; `over`: nobody waits for it any more. At once for one that
    /// is no first start.
    pub(super) fn notes_run(&self, over: &AtomicBool, until: Instant) {
        let mut again = AGAIN;
        while self.began.is_here() && !over.load(Ordering::Relaxed) && Instant::now() < until {
            let there = engine::found(&self.socket, &self.want).ok().flatten();
            let run = there.as_ref().map(run_of).unwrap_or_default();
            if !run.is_empty() {
                return match self.first.runs_as(&self.all_its(), &run) {
                    Ok(()) => self.began.is_noted(),
                    Err(e) => self.says(&e),
                };
            }
            std::thread::sleep(again);
            again = (again * 2).min(AGAIN_MAX);
        }
    }

    /// It is ready: its first start is finished, if this was it.
    pub(super) fn is_ready_now(&self) {
        // Not knowing what it runs is no reason to say that it is not ready.
        let ran = engine::ran(&self.socket, &self.want).ok();
        if let Err(e) = self
            .first
            .settle(&self.want, ran.as_ref(), self.began.is_here())
        {
            self.says(&e);
        }
    }

    /// It is not ready in its time, and runs on.
    pub(super) fn is_late(&self) {
        self.may_be_missed(LATE);
    }

    fn may_be_missed(&self, why: &str) {
        if let Err(e) = self.first.missed(&self.all_its(), why) {
            self.says(&e);
        }
    }

    fn says(&self, e: &str) {
        crate::say::say(format_args!("container {}: {e}", self.want.block));
    }

    /// A client may finish its first start ([`ContainerPlanner::answered`]).
    pub(crate) fn is_open(&self) -> bool {
        self.began.open.load(Ordering::Relaxed)
    }

    /// A client that came to doze's address was answered by its program (blocking, for a moment).
    pub(crate) fn answered(&self) {
        if !self.began.open.swap(false, Ordering::Relaxed) {
            return;
        }
        let its = self.all_its();
        let noted = engine::found(&self.socket, &self.want).and_then(|v| match v {
            Some(v) => self.first.used(&its, &run_of(&v)),
            None => Ok(()),
        });
        if let Err(e) = noted {
            // The next client is one more chance.
            self.began.open.store(true, Ordering::Relaxed);
            self.says(&e);
        }
    }

    /// Before what a killed daemon left of it is stopped (blocking): a first start that is finished meanwhile is noted, and one
    /// at work has until `within` to be, unless `over`. `say` hears what is waited for, every few seconds: whoever started
    /// this daemon waits for its words. An engine that does not run is not started for it.
    pub(crate) fn left_alone(
        &self,
        within: Duration,
        over: &dyn Fn() -> bool,
        say: &mut dyn FnMut(String),
    ) {
        match doze_containers_client::daemon_runs(&self.socket) {
            true => self.watched_again(within, over, say),
            false => self.may_be_missed(ALONE),
        }
    }

    fn watched_again(
        &self,
        within: Duration,
        over: &dyn Fn() -> bool,
        say: &mut dyn FnMut(String),
    ) {
        let its = self.all_its();
        let marks = self.first.marks(&its);
        let sets_up = |m: &&Mark| unfinished::sets_up(std::slice::from_ref(*m));
        let Some(mark) = marks.iter().find(sets_up) else {
            return;
        };
        let since = Instant::now();
        let mut said = None;
        loop {
            let there = engine::found(&self.socket, &self.want).ok().flatten();
            let up = there.filter(|v| {
                engine::is_up(v) && v.phase != ContainerPhase::Asleep && run_of(v) == mark.run
            });
            match up {
                Some(v) if is_ready(&v) => return self.is_ready_now(),
                Some(_) if since.elapsed() < within && !over() => {}
                _ => return self.may_be_missed(ALONE),
            }
            if said.is_none_or(|at: Instant| at.elapsed() >= SAY_EVERY) {
                say(format!(
                    "{} is in its first start, which a stopped daemon left at work: waiting for it to finish ({}s so far, {}s at most)",
                    self.want.block,
                    since.elapsed().as_secs(),
                    within.as_secs()
                ));
                said = Some(Instant::now());
            }
            std::thread::sleep(LOOKS);
        }
    }
}

#[cfg(test)]
#[path = "first_run_tests.rs"]
mod tests;
