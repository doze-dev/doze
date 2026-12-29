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
//! | its port carries UDP alone, or it has none         | is finished with its check: nobody can tell               |
//! | the engine does not say what listens (an old one)  | the same                                                  |
//! | its port listens, and its check does not pass      | is late; its data may be whole                            |
//!
//! Until it is finished no idle rule puts it to sleep, however long that is: that would cut it (`rest.rs`).

use super::first_run::run_of;
use super::main_port::{Decides, listens};
use super::unfinished::{self, Mark, OPEN, SHUT};
use super::{ContainerPlanner, engine};
use doze_containers_proto::control::ContainerView;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// How often it is looked whether the port of one listens whose check does not pass.
const LOOKS: Duration = Duration::from_secs(2);

impl ContainerPlanner {
    /// Its main port, when one can tell whether it listens.
    fn port(&self) -> Option<u16> {
        self.want.port.filter(|_| self.want.protocol.tcp())
    }

    /// Whether its main port is open in `v`; `None`: nobody can tell.
    pub(super) fn is_open_in(&self, v: &ContainerView) -> Option<bool> {
        let port = self.port()?;
        v.listening.as_ref()?;
        Some(listens(v, port))
    }

    /// The port that has to be open before its first start is finished; `None`: it is finished, or its check is that port.
    pub(super) fn waits_for_port(&self) -> Option<u16> {
        let checks = self.want.ready.as_ref().is_some_and(|p| p.kind != "tcp");
        self.port()
            .filter(|_| checks && self.began.shut.load(Ordering::Relaxed))
    }

    /// What makes it ready as the engine judges it by now.
    pub(super) fn decides(&self) -> Decides {
        match self.waits_for_port() {
            Some(port) if self.began.by_port.load(Ordering::Relaxed) => Decides::Port(port),
            _ => Decides::of(&self.want),
        }
    }

    /// Its main port, when that is shut in `v` and it is not ready for that.
    pub(super) fn main_shut(&self, v: &ContainerView) -> Option<u16> {
        let decides = self.waits_for_port().map(Decides::Port);
        decides.unwrap_or_else(|| self.decides()).shut(v)
    }

    /// Its check passes for as long as it had, and its port is still shut: it is awake, and not finished.
    pub(super) fn is_awake_by_its_check(&self) {
        let Some(port) = self.waits_for_port() else {
            return self.is_ready_now();
        };
        self.may_be_missed(SHUT);
        let marks = self.first.marks(&self.all_its());
        if !unfinished::sets_up(&marks)
            && let Err(e) = self.settled_by_check()
        {
            // Another image than one that sets itself up once is never asked about.
            self.says(&e);
        }
        crate::say::say(format_args!(
            "{} is awake by its `ready` check, but nothing listens on its port {port} for others than itself: it may still be setting itself up, so it is not put to sleep before something does. One that serves nobody outside needs no `port`",
            self.want.block
        ));
    }

    fn settled_by_check(&self) -> Result<(), String> {
        let ran = engine::ran(&self.socket, &self.want).ok();
        self.first.settle(&self.want, ran.as_ref(), false)
    }

    /// Notes that its port listens while its check does not pass: its data may be whole. Comes back once it is noted.
    pub(super) async fn opens(&self) {
        loop {
            tokio::time::sleep(LOOKS).await;
            let me = self.clone();
            let look = move || {
                let there = engine::found(&me.socket, &me.want).ok().flatten();
                let open = there.is_some_and(|v| me.is_open_in(&v) == Some(true));
                if open {
                    me.may_be_missed(OPEN);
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
        if self.is_open_in(v) != Some(true) {
            return Ok(());
        }
        let its = self.all_its();
        let run = run_of(v);
        let first = |m: &Mark| unfinished::sets_up(std::slice::from_ref(m));
        let is_check = self.want.ready.as_ref().is_none_or(|p| p.kind == "tcp");
        let waited = |m: &Mark| first(m) && (is_check || m.missed == SHUT) && m.run == run;
        if self.first.marks(&its).iter().any(waited) {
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
        if let Ok(Some(v)) = engine::found(&self.socket, &self.want)
            && let Err(e) = self.opened_since(&v)
        {
            self.says(&e);
        }
        open().then(|| BY.to_owned())
    }

    /// What `doze status` says beside it while it is awake; `None`: nothing.
    pub(crate) fn first_start_said(&self) -> Option<String> {
        if self.began.half.load(Ordering::Relaxed) {
            return Some(
                "runs on a first start that was not seen to finish; its next start asks about that"
                    .into(),
            );
        }
        let port = self.waits_for_port()?;
        Some(format!("nothing listens on its port {port} yet"))
    }
}

#[cfg(test)]
#[path = "first_port_tests.rs"]
mod tests;
