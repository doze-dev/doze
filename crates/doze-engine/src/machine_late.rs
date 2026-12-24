//! A start whose processes run and are not ready in their time, where something outside this engine says so
//! ([`crate::ready::Readiness`]): its waiters are answered, and nothing is stopped.

use super::{Decision, Effect, Machine};
use crate::error::Error;
use crate::events::{Cause, Event, Kind};
use crate::lifecycle::Now;
use crate::ready::Late;
use std::time::Duration;

impl Machine {
    /// Start `boot` of `name`, registered, is late (`why`: what was missing). The start is over; its unit runs on and
    /// keeps what it needs. It is no failure in a row: nothing ended. A cancelled start is cancelled.
    pub fn boot_late(
        &mut self,
        name: &str,
        boot: u64,
        why: &str,
        took: Duration,
        now: Now,
    ) -> Vec<Effect> {
        if !self.current_boot(name, boot) {
            return Vec::new();
        }
        if self.ctl(name).cancel_boot {
            return self.boot_cancelled(name, boot, now);
        }
        let c = self.ctl(name);
        c.boot = None;
        if c.unit.is_none() {
            return Vec::new();
        }
        self.table.mark_late(name, why);
        vec![Effect::Journal(
            Event::new(Kind::Failed, name).took(took).detail(why),
        )]
    }

    /// What is said now of unit `generation` of `name`, which is late. Nothing for another unit, or one not late.
    pub fn late_said(&mut self, name: &str, generation: u64, said: &Late, now: Now) {
        if self.is_unit(name, generation) {
            self.table.late_said(name, said, now);
        }
    }

    fn is_unit(&self, name: &str, generation: u64) -> bool {
        let unit = self.ctl.get(name).and_then(|c| c.unit.as_ref());
        unit.is_some_and(|u| u.0 == generation)
    }

    /// Unit `generation` of `name`, which was late, is ready after all. Nothing for another unit, or one not late.
    pub fn late_ready(
        &mut self,
        name: &str,
        generation: u64,
        took: Duration,
        now: Now,
    ) -> Vec<Effect> {
        if !self.is_unit(name, generation) || !self.table.late_ready(name, now) {
            return Vec::new();
        }
        vec![Effect::Journal(Event::new(Kind::Ready, name).took(took))]
    }

    /// What a wake of one that runs comes to. A late one is running for a connection, which is tried once and may be
    /// taken by now; who waits for it to be ready hears at once what is missing.
    pub(super) fn running(&self, name: &str, cause: &Cause) -> Decision {
        match self.table.late(name) {
            Some(why) if *cause != Cause::Connection => {
                Decision::Refuse(Error::Timeout(why.into()))
            }
            _ => Decision::Running,
        }
    }
}
