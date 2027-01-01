//! Which run of a container its first start is, and what doze sees of that run. Only that run can finish the first start
//! (`unfinished.rs`): another one, that a person began with `docker start`, finds the files of the first and is ready at once,
//! on a part of a set-up.
//!
//! | What is seen                                              | What is noted                                       |
//! |-----------------------------------------------------------|-----------------------------------------------------|
//! | the container runs, by another run than the one before     | which run that is                                   |
//! | that run is ready, and its port is open (`first_port.rs`, `no_port.rs`) | finished                             |
//! | that run answered a client that came to doze's address    | finished: its data may be in it, whatever `ready` says |
//! | it is not ready in its time                               | that doze may miss it                               |
//! | it is another run that is ready, or answers               | nothing                                             |
//! | doze's daemon was killed meanwhile, and that run is ready | finished                                            |
//! | the same, and it is at work still                         | it goes on, and the next daemon takes it up         |
//! | the same, but its block is another one by now             | it is waited for, [`LEFT_WAITS`] at most            |
//! | the same, and it takes longer                             | nothing: the stop that follows cuts it              |
//! | the same, and it has ended, or nobody can say             | that doze may have missed it                        |

use super::unfinished::{self, ALONE, Came, LATE, Mark, SHUT, UNSEEN};
use super::{ContainerPlanner, engine};
use doze_containers_proto::control::{ContainerPhase, ContainerView, ReadyState};
use doze_engine::leftovers::SAY_EVERY;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How long a first start that a killed daemon left at work is waited for before it is stopped.
pub(crate) const LEFT_WAITS: Duration = Duration::from_secs(120);
/// What is said of it meanwhile, after its name.
pub const LEFT_AT_WORK: &str = " is in its first start, which a stopped daemon left at work";
/// The same of one that the next daemon takes up.
pub(crate) const LEFT_GOES_ON: &str =
    " is in its first start, which a stopped daemon left at work: it goes on";
/// How often it is looked at meanwhile.
const LOOKS: Duration = Duration::from_millis(250);
/// The same where its ports have to be read in the container.
const LOOKS_INSIDE: Duration = Duration::from_secs(1);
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
    /// Which start of it this is: what still waits for an earlier one leaves this one alone.
    nth: AtomicU64,
    /// The run before it, which the engine shows for a moment longer.
    before: Mutex<String>,
    /// Its port has to be open before it is finished (`first_port.rs`).
    pub(super) shut: AtomicBool,
    /// The engine judges it by its port by now, its check having passed.
    pub(super) by_port: AtomicBool,
    /// Its check passed in this start: nothing but its port is missing.
    pub(super) passed: AtomicBool,
    /// When that was, in this daemon.
    pub(super) passed_at: Mutex<Option<Instant>>,
    /// It is awake by its check alone, and nothing else can show that it is finished (`no_port.rs`).
    pub(super) unseen: AtomicBool,
    /// The ports beside its own on which it listens then (`port_meant.rs`).
    pub(super) others: Mutex<Vec<u16>>,
    /// It runs on what a first start left that was not seen to finish, and somebody else started it.
    pub(super) half: AtomicBool,
    /// It was stopped for a copy, and is what it was again when that is done: first the one, then the other.
    pub(super) copied: AtomicBool,
    pub(super) resumes: AtomicBool,
    /// When who waits for its port last had it looked at.
    #[cfg(unix)]
    pub(super) looked: Mutex<super::fresh_look::Looked>,
}

impl Began {
    /// A program is about to be started on volumes that are noted so; `new`: nothing was started on them before. `fresh`: nor
    /// was its container. `shown`: the run that the engine shows by now, and whether it goes on; else it is the one before.
    pub(super) fn begins(
        &self,
        marks: &[Mark],
        (new, fresh): (bool, bool),
        (shown, goes_on): (String, bool),
    ) {
        self.nth.fetch_add(1, Ordering::Relaxed);
        let sets_up = unfinished::sets_up(marks);
        let begun = marks.iter().any(|m| !m.settled && m.came == Came::Begun);
        let other = |m: &Mark| m.came == Came::Begun && !m.run.is_empty() && m.run != shown;
        let half = |m: &Mark| !m.settled && (m.came.is_half() || other(m));
        let half = goes_on && marks.iter().any(half);
        *crate::lock(&self.before) = if goes_on { String::new() } else { shown };
        self.shut
            .store(sets_up || fresh && begun, Ordering::Relaxed);
        self.by_port.store(false, Ordering::Relaxed);
        self.passed.store(false, Ordering::Relaxed);
        self.unseen.store(false, Ordering::Relaxed);
        *crate::lock(&self.passed_at) = None;
        crate::lock(&self.others).clear();
        self.half.store(half, Ordering::Relaxed);
        self.here.store(sets_up && new, Ordering::Relaxed);
        self.open.store(sets_up, Ordering::Relaxed);
    }

    /// A person says so of what it made, and it runs.
    pub(super) fn is_good(&self) {
        for asks in [
            &self.shut,
            &self.by_port,
            &self.half,
            &self.open,
            &self.unseen,
        ] {
            asks.store(false, Ordering::Relaxed);
        }
    }

    pub(super) fn is_here(&self) -> bool {
        self.here.load(Ordering::Relaxed)
    }

    /// Whether `v` shows the run that was waited for, and not the one before it.
    fn shows(&self, v: &ContainerView) -> bool {
        let up = engine::is_up(v) && v.phase != ContainerPhase::Asleep;
        let run = run_of(v);
        up && !run.is_empty() && run != *crate::lock(&self.before)
    }

    /// Nothing is owed any more: the run is noted, or over.
    pub(super) fn is_noted(&self) {
        self.here.store(false, Ordering::Relaxed);
    }

    pub(super) fn nth(&self) -> u64 {
        self.nth.load(Ordering::Relaxed)
    }

    /// Nobody waits any more for the start `nth`; a later one may have begun meanwhile.
    pub(super) fn is_over(&self, nth: u64) {
        if self.nth() == nth {
            self.is_noted();
        }
    }
}

/// Which run of its container `v` shows; empty: it never ran.
pub(super) fn run_of(v: &ContainerView) -> String {
    let started = v.started_ms.map(|at| format!("{}/{at}", v.id));
    started.unwrap_or_default()
}

pub(super) fn is_ready(v: &ContainerView) -> bool {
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
            if let Some(v) = there.filter(|v| self.began.shows(v)) {
                return match self.first.runs_as(&self.all_its(), &run_of(&v)) {
                    Ok(()) => self.began.is_noted(),
                    Err(e) => self.says(&e),
                };
            }
            std::thread::sleep(again);
            again = (again * 2).min(AGAIN_MAX);
        }
    }

    /// Whether `run` is up in `v`.
    pub(super) fn is_up_in(&self, v: &ContainerView, run: &str) -> bool {
        engine::is_up(v) && v.phase != ContainerPhase::Asleep && run_of(v) == run
    }

    /// It is ready: its first start is finished, if this was it.
    pub(super) fn is_ready_now(&self) {
        self.began.shut.store(false, Ordering::Relaxed);
        self.began.by_port.store(false, Ordering::Relaxed);
        self.began.unseen.store(false, Ordering::Relaxed);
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
        self.looks_at_ports();
    }

    pub(super) fn may_be_missed(&self, why: &str) {
        if let Err(e) = self.first.missed(&self.all_its(), why) {
            self.says(&e);
        }
    }

    pub(super) fn says(&self, e: &str) {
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
        if noted.is_ok() {
            self.began.shut.store(false, Ordering::Relaxed);
        }
        if let Err(e) = noted {
            // The next client is one more chance.
            self.began.open.store(true, Ordering::Relaxed);
            self.says(&e);
        }
    }

    /// A first start that a killed daemon left is at work, and this daemon can go on with its container as it is (blocking, for a
    /// moment). An engine that does not run is not started for it.
    pub(crate) fn goes_on(&self) -> bool {
        if !doze_containers_client::daemon_runs(&self.socket) || self.blocked_now().is_some() {
            return false;
        }
        let marks = self.first.marks(&self.all_its());
        let sets_up = |m: &&Mark| unfinished::sets_up(std::slice::from_ref(*m));
        let Some(mark) = marks.iter().find(sets_up) else {
            return false;
        };
        let there = engine::found(&self.socket, &self.want).ok().flatten();
        // One that is finished was noted so by the look before, and is none any more.
        there.is_some_and(|v| {
            self.is_up_in(&v, &mark.run)
                && engine::is_its(&self.socket, &self.want, &v, &self.any_image)
        })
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
            let up = there.filter(|v| self.is_up_in(v, &mark.run));
            let up = up.map(|v| match is_ready(&v) {
                true => self.with_ports(v),
                false => v,
            });
            match up {
                Some(v) if is_ready(&v) && self.is_over_in(&v, &marks) => {
                    return self.is_ready_now();
                }
                Some(_) if since.elapsed() < within && !over() => {}
                Some(v) => return self.is_left_unfinished(&v),
                None => return self.may_be_missed(ALONE),
            }
            if said.is_none_or(|at: Instant| at.elapsed() >= SAY_EVERY) {
                say(format!(
                    "{}{LEFT_AT_WORK}: waiting for it to finish ({}s so far, {}s at most)",
                    self.want.block,
                    since.elapsed().as_secs(),
                    within.as_secs()
                ));
                said = Some(Instant::now());
            }
            std::thread::sleep(match self.port() {
                Some(_) => LOOKS,
                None => LOOKS_INSIDE,
            });
        }
    }

    /// It is up in `v`, nobody waits for it any more, and it is not finished as the engine sees it now. While its check still has time it is
    /// at work, and doze missed nothing: a stop cuts it, and the next look into it says so.
    fn is_left_unfinished(&self, v: &ContainerView) {
        match v.ready.as_ref().map(|r| r.state) {
            Some(ReadyState::Starting) => {}
            Some(ReadyState::NotReady) => self.may_be_missed(LATE),
            Some(ReadyState::Ready) => {
                let is_shut = self.is_open_in(v).is_some();
                self.may_be_missed(if is_shut { SHUT } else { UNSEEN });
                if let Err(e) = self.opened_since(v) {
                    self.says(&e);
                }
            }
            None => self.may_be_missed(ALONE),
        }
    }

    /// Its first start is not finished, as it is noted now.
    pub(crate) fn is_unfinished(&self) -> bool {
        let marks = self.first.marks(&self.all_its());
        unfinished::sets_up(&marks) && self.was_open(&marks).is_none()
    }

    /// Its block names no port and has it run another program than its image does: that sets nothing up.
    pub(super) fn is_a_job(&self) -> bool {
        self.port().is_none() && !unfinished::is_at_work(&self.first.marks(&self.all_its()))
    }

    /// It does not run, and its first start was cut off: its next start is refused before a person has said what becomes of its
    /// data. Its notes are read only while this daemon holds that start to be open.
    pub(crate) fn is_cut_off(&self) -> bool {
        use super::truth::Seen::{Asleep, Gone, Halted, Stopped};
        let down = matches!(self.seen(), Asleep | Gone | Halted | Stopped);
        let unfinished = || self.is_unfinished() && !self.is_a_job();
        down && self.is_open() && (unfinished() || self.noted_unfinished().is_some())
    }
}

#[cfg(all(test, unix))]
#[path = "first_run_tests.rs"]
mod tests;
