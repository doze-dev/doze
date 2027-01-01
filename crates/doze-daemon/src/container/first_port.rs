//! When a first start counts as finished: its port is open. The check of a block, `ready = exec("pg_isready -U app")`, asks
//! the server on its own socket, where a database image answers while it still sets itself up: the server that runs the
//! scripts of the first start listens on that socket or on the loopback alone, and is stopped when they are done. So on the
//! first start of a container on new data its check is not enough. Its `port` has to listen for others too, which the
//! containers engine sees from inside.
//!
//! | The container                                      | Its first start                                           |
//! |----------------------------------------------------|-----------------------------------------------------------|
//! | its check passes and its main port listens         | is finished                                               |
//! | its check passes, and its port is shut             | is waited for, and that is said; for its own time at most |
//! | the same, and that time is over                    | it is awake, as its check says, but not noted as finished |
//! | its block names no TCP port, or nobody can tell    | goes by what its image says, or by time (`no_port.rs`)    |
//! | its port listens, and its check does not pass      | is late; its data may be whole                            |
//!
//! Until it is finished no idle rule puts it to sleep, however long that is: that would cut it (`rest.rs`).

use super::first_run::{is_ready, run_of};
use super::main_port::{Decides, listens};
use super::unfinished::{self, Mark, OPEN, SHUT};
use super::{ContainerPlanner, engine};
use doze_containers_proto::control::ContainerView;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// How often it is looked whether the port of one listens whose check does not pass.
const LOOKS: Duration = Duration::from_secs(2);
/// The waits between two looks at one that is awake by its check alone: the first, doubled up to the other. The engine
/// itself looks at the ports of one that is ready twice a minute; who waits looks for themselves (`fresh_look.rs`).
const AWAKE_LOOKS: Duration = Duration::from_secs(5);
const AWAKE_LOOKS_MAX: Duration = Duration::from_secs(30);
/// How often who needs it looks whether that is over.
const NEEDED_LOOKS: Duration = Duration::from_millis(500);

impl ContainerPlanner {
    /// Whether its main port is open in `v`, or one that its image serves on when its block names none; `None`: nobody can tell.
    pub(super) fn is_open_in(&self, v: &ContainerView) -> Option<bool> {
        let its = self.its_ports();
        v.listening.as_ref().filter(|_| !its.is_empty())?;
        Some(its.iter().any(|port| listens(v, *port)))
    }

    /// The port that has to be open before its first start is finished, the lowest when one of its image's has to be; `None`: it is
    /// finished, its check is that port, or no port can show it.
    pub(super) fn waits_for_port(&self) -> Option<u16> {
        if !self.began.shut.load(Ordering::Relaxed) {
            return None;
        }
        match self.port() {
            Some(port) => (!self.is_judged_by_port()).then_some(port),
            None => self.its_ports().first().copied(),
        }
    }

    /// The same, of a port that its block names: the engine publishes that, and judges by it.
    fn waits_for_its_own(&self) -> Option<u16> {
        self.port()?;
        self.waits_for_port()
    }

    /// What makes it ready as the engine judges it by now.
    pub(super) fn decides(&self) -> Decides {
        match self.waits_for_its_own() {
            Some(port) if self.began.by_port.load(Ordering::Relaxed) => Decides::Port(port),
            _ => Decides::of(&self.want),
        }
    }

    /// Its main port, when that is shut in `v` and it is not ready for that.
    pub(super) fn main_shut(&self, v: &ContainerView) -> Option<u16> {
        let decides = self.waits_for_its_own().map(Decides::Port);
        decides.unwrap_or_else(|| self.decides()).shut(v)
    }

    /// Its check passes for as long as it had, and its port is still shut: it is awake, and not finished.
    pub(super) fn is_awake_by_its_check(&self) {
        let Some(nothing) = self.nothing_listens() else {
            return self.is_ready_now();
        };
        self.may_be_missed(SHUT);
        self.looks_at_ports();
        if self.waits_for_port().is_none() {
            return self.is_ready_now();
        }
        let marks = self.first.marks(&self.all_its());
        if !unfinished::sets_up(&marks)
            && let Err(e) = self.settled_by_check()
        {
            // Another image than one that sets itself up once is never asked about.
            self.says(&e);
        }
        crate::say::say(format_args!(
            "{} is awake{}, but {nothing} for others than itself{}: it may still be setting itself up, so it is not put to sleep before something does. {}",
            self.want.block,
            if self.want.ready.is_some() {
                " by its `ready` check"
            } else {
                ""
            },
            self.others_said(" (is that its `port`?)"),
            self.way_out()
        ));
    }

    fn settled_by_check(&self) -> Result<(), String> {
        let ran = engine::ran(&self.socket, &self.want).ok();
        self.first.settle(&self.want, ran.as_ref(), false)
    }

    /// Looks at its ports as they are now, for what they say of its first start (blocking, for a moment).
    pub(super) fn looks_at_ports(&self) {
        if let Ok(Some(v)) = engine::found(&self.socket, &self.want)
            && let Err(e) = self.opened_since(&self.with_ports(v))
        {
            self.says(&e);
        }
    }

    /// Looks now and then at the port of one that is awake by its check alone, until it is open or that start is over: what is
    /// said of it is over then too, and it may sleep.
    pub(super) async fn port_opens_late(self, nth: u64) {
        let mut wait = AWAKE_LOOKS;
        loop {
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(AWAKE_LOOKS_MAX);
            let me = self.clone();
            let look = move || {
                let runs = doze_containers_client::daemon_runs(&me.socket);
                me.waits_on(nth, runs) && me.is_up_now()
            };
            if !matches!(doze_os::task::apart("look", look).await, Ok(true)) {
                break;
            }
        }
        if self.began.nth() == nth {
            self.use_ended();
        }
    }

    /// Whether the start `nth` still waits for its port, looked at now. `engine_runs`: one that does not is not started for it.
    pub(super) fn waits_on(&self, nth: u64, engine_runs: bool) -> bool {
        let waits =
            || self.began.nth() == nth && (self.waits_for_port().is_some() || self.is_unseen());
        if waits() && engine_runs {
            self.looks_at_ports();
        }
        waits()
    }

    /// As far as the daemon has heard.
    fn is_up_now(&self) -> bool {
        use super::truth::Seen::{Asleep, Gone, Halted, Stopped};
        !matches!(self.seen(), Asleep | Gone | Halted | Stopped)
    }

    /// Why what needs it is not started yet, though it is awake by its check: it may be in the middle of its first start.
    /// `None`: nothing says so. One that listens on another port is no more at work, and an image that sets nothing up never is.
    pub(super) fn is_at_work(&self) -> Option<String> {
        Some(super::at_work_said(&self.want.block, &self.why_at_work()?))
    }

    /// Why one thinks so, for a project that uses a shared one too: it says that with its own block's name.
    pub(crate) fn why_at_work(&self) -> Option<String> {
        let nothing = self.nothing_listens().filter(|_| self.is_open())?;
        let left = self.began.half.load(Ordering::Relaxed)
            || !self.other_ports().is_empty()
            || self.had_its_time();
        (!left && self.is_up_now()).then(|| format!("{nothing} yet"))
    }

    /// Comes back once that is over, which is looked at meanwhile.
    pub(super) async fn is_no_more_at_work(&self) {
        while self.is_at_work().is_some() {
            let me = self.clone();
            let _ = doze_os::task::apart("look", move || me.looks_now()).await;
            if self.is_at_work().is_none() {
                return;
            }
            tokio::time::sleep(NEEDED_LOOKS).await;
        }
    }

    /// Notes that its port listens while its check does not pass: its data may be whole. Comes back once it is noted.
    pub(super) async fn opens(&self) {
        loop {
            tokio::time::sleep(LOOKS).await;
            let me = self.clone();
            let look = move || {
                let there = engine::found(&me.socket, &me.want).ok().flatten();
                let Some(v) = there else {
                    return false;
                };
                let open = me.is_open_in(&v) == Some(true);
                if open {
                    me.may_be_missed(OPEN);
                } else if let Err(e) = me.opened_since(&v) {
                    me.says(&e);
                }
                open
            };
            if let Ok(true) = doze_os::task::apart("look", look).await {
                return;
            }
        }
    }

    /// Its check had passed, or is its port, and only that was missing: it is open in `v`, of the same run, so it is finished.
    pub(super) fn opened_since(&self, v: &ContainerView) -> Result<(), String> {
        let its = self.all_its();
        let marks = self.first.marks(&its);
        let open = self.is_open_in(v);
        if open.is_none() && self.is_over_in(v, &marks) {
            self.began.shut.store(false, Ordering::Relaxed);
            return self.first.used(&its, &run_of(v));
        }
        if open != Some(true) {
            return self.notes_others(v, &marks);
        }
        let run = run_of(v);
        let first = |m: &Mark| unfinished::sets_up(std::slice::from_ref(m));
        let is_check = self.is_judged_by_port();
        // The port is the image's own, so the engine judges it by its check alone.
        let passed = self.port().is_none() && is_ready(v);
        let waited =
            |m: &Mark| first(m) && (is_check || passed || m.missed == SHUT) && m.run == run;
        if marks.iter().any(waited) {
            self.first.used(&its, &run)?;
        }
        self.began.shut.store(false, Ordering::Relaxed);
        Ok(())
    }

    /// Why it is not put to sleep for being idle (blocking, for a moment): a first start that is not finished would be cut.
    /// `None`: it may sleep.
    pub(super) fn first_start_runs(&self) -> Option<String> {
        const BY: &str = "its first start is not seen to be finished";
        let open = || {
            let sets_up = unfinished::sets_up(&self.first.marks(&self.all_its()));
            sets_up || self.waits_for_port().is_some()
        };
        if !open() {
            return None;
        }
        // One that finished without a word is found here.
        self.looks_at_ports();
        open().then(|| BY.to_owned())
    }

    /// Whether a stop now cuts its first start, in the wire's word ([`doze_control::InstanceView::first_start`]); empty: it cuts
    /// none. In every state it runs in, also before it is awake and when it is late. Its notes are read only while this daemon
    /// holds it to be open.
    pub(crate) fn first_start_word(&self) -> &'static str {
        use super::truth::Seen::{Awake, Unknown};
        if !self.is_open() || self.began.half.load(Ordering::Relaxed) || !self.is_up_now() {
            return "";
        }
        let marks = self.first.marks(&self.all_its());
        if !unfinished::sets_up(&marks) || self.was_open(&marks).is_some() {
            return "";
        }
        let at_work = match self.seen() {
            Awake => self.why_at_work().is_some(),
            Unknown => false,
            _ => self.other_ports().is_empty(),
        };
        if at_work { "at_work" } else { "unfinished" }
    }

    /// What `doze status` says beside it while it is awake, after what that is about; `None`: nothing.
    pub(crate) fn first_start_said(&self) -> Option<(&'static str, String)> {
        if self.began.half.load(Ordering::Relaxed) {
            let said =
                "runs on a first start that was not seen to finish; its next start asks about that";
            return Some(("half_made", said.into()));
        }
        let nothing = self.nothing_listens()?;
        let said = format!("{nothing} yet{}", self.others_said(""));
        Some(("first_start", said))
    }
}

#[cfg(test)]
#[path = "first_port_tests.rs"]
pub(super) mod tests;
