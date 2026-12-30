//! What an idle time that is up comes to where connections do not tell it all: a program that works by itself
//! ([`crate::work`]), and an idle sleep that somebody outside this engine decides ([`crate::rest`]): the run it is about, while they are asked,
//! and what their answer comes to.

use super::{Effect, Machine};
use crate::events::Cause;
use crate::lifecycle::Now;
use std::time::{Duration, Instant};

impl Machine {
    /// The reaper's tick ([`Machine::reap`]), where `elsewhere` says for which instances somebody else is asked first:
    /// those that are due, each with its run. Until [`Machine::rested`] or [`Machine::not_rested`] they are not due
    /// again, and a wake of one waits.
    pub fn reap_or_ask(
        &mut self,
        elsewhere: &dyn Fn(&str) -> bool,
        now: Now,
    ) -> (Vec<Effect>, Vec<(String, u64)>) {
        let (ask, stop): (Vec<String>, _) =
            self.due(now).into_iter().partition(|name| elsewhere(name));
        let mut asked = Vec::new();
        for name in ask {
            if let Some(generation) = self.unit(&name) {
                self.ctl(&name).resting = Some(generation);
                asked.push((name, generation));
            }
        }
        let mut fx = Vec::new();
        for name in stop {
            fx.extend(self.stop(&name, Cause::Idle).unwrap_or_default());
        }
        (fx, asked)
    }

    /// Whether somebody is being asked if the run of `name` may sleep.
    pub fn resting(&self, name: &str) -> bool {
        self.ctl
            .get(name)
            .is_some_and(|c| c.resting.is_some() && c.resting == c.unit.as_ref().map(|u| u.0))
    }

    /// Run `generation` of `name` sleeps there: it is stopped here. Nothing when it was stopped meanwhile.
    pub fn rested(&mut self, name: &str, generation: u64) -> Vec<Effect> {
        self.answered(name, generation);
        self.stop_unit(name, generation, Cause::Idle)
            .unwrap_or_default()
    }

    /// Run `generation` of `name` is in use there: held awake by it until [`Machine::use_over`].
    pub fn not_rested(&mut self, name: &str, generation: u64, by: &str) {
        self.answered(name, generation);
        if self.unit(name) == Some(generation) {
            self.table.mark_used(name, by);
        }
    }

    /// Whether run `generation` of `name` is held awake by a use seen elsewhere.
    pub fn is_used(&self, name: &str, generation: u64) -> bool {
        self.unit(name) == Some(generation) && self.table.used(name).is_some()
    }

    /// A use of run `generation` of `name` has ended: its idle time starts now.
    pub fn use_over(&mut self, name: &str, generation: u64, now: Now) {
        if self.is_used(name, generation) {
            self.table.use_over(name, now);
        }
    }

    /// Each whose idle time runs: its run, the process of it, and when that time is up.
    pub fn resting_until(&self) -> Vec<(String, u64, u32, Instant)> {
        let times = self.table.sleep_times(self.idle);
        let one = |(name, at): (&str, Instant)| {
            let (run, pid, _) = self.ctl.get(name)?.unit.as_ref()?;
            Some((name.to_owned(), *run, *pid, at))
        };
        times.filter_map(one).collect()
    }

    /// Run `generation` of `name` has worked in the idle time that is up at `now`, as `by` says: it is given another.
    /// How long it has gone on so; `None`, and nothing is changed, when somebody uses it by now, or it is stopped.
    pub fn works(&mut self, name: &str, generation: u64, by: &str, now: Now) -> Option<Duration> {
        let due = self.due(now).iter().any(|n| n == name);
        (due && self.unit(name) == Some(generation)).then(|| self.table.mark_working(name, by, now))
    }

    /// Takes back what `from` reported of each that does not work any more.
    pub fn work_is_over(&mut self, from: &str) -> Vec<Effect> {
        let runs: Vec<(String, u64)> = self
            .ctl
            .iter()
            .filter(|(name, _)| self.table.working(name).is_none())
            .filter_map(|(name, c)| Some((name.clone(), c.unit.as_ref()?.0)))
            .collect();
        let mut fx = Vec::new();
        for (name, run) in runs {
            fx.extend(self.report(&name, run, from, Vec::new()));
        }
        fx
    }

    fn answered(&mut self, name: &str, generation: u64) {
        let c = self.ctl(name);
        if c.resting == Some(generation) {
            c.resting = None;
        }
    }
}
