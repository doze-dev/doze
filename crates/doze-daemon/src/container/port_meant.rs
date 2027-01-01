//! A `port` that is not the one its program listens on. A first start then never counts as finished (`first_port.rs`), though
//! its data is whole. So the ports that it does listen on for others are noted with its volumes: whoever is told that nothing
//! listens on its `port` is told which does, and a block that names one of them from then on had finished its first start.
//!
//! | Its first start                                        | The other ports are                                  |
//! |--------------------------------------------------------|------------------------------------------------------|
//! | its check has not passed                               | not noted: it may be at work                         |
//! | its check passed, or is its port alone                 | noted, for its run                                   |
//! | and its block names one of them now                    | what finishes it, also when it was stopped or refused |

use super::ContainerPlanner;
use super::first_run::run_of;
use super::unfinished::{self, Mark, SHUT};
use doze_containers_proto::control::ContainerView;
use std::fmt::Write as _;
use std::sync::atomic::Ordering;

impl ContainerPlanner {
    /// Notes on which ports beside its own it listens for others in `v`, once nothing but its own is missing.
    pub(super) fn notes_others(&self, v: &ContainerView, marks: &[Mark]) -> Result<(), String> {
        let its_own = self.its_ports();
        let Some(open) = v.listening.as_ref().filter(|_| !its_own.is_empty()) else {
            return Ok(());
        };
        let run = run_of(v);
        let its = |m: &&Mark| m.run == run && unfinished::sets_up(std::slice::from_ref(*m));
        let first: Vec<&Mark> = marks.iter().filter(its).collect();
        let passed = self.began.passed.load(Ordering::Relaxed);
        let passed = passed || first.iter().any(|m| m.missed == SHUT);
        if !passed && !self.is_judged_by_port() {
            return Ok(());
        }
        let others: Vec<u16> = open
            .iter()
            .copied()
            .filter(|p| !its_own.contains(p))
            .collect();
        crate::lock(&self.began.others).clone_from(&others);
        if others.is_empty() || first.iter().all(|m| m.opened == others) {
            return Ok(());
        }
        let passed = passed && !self.is_judged_by_port();
        self.first.opened(&self.all_its(), &run, (&others, passed))
    }

    /// Those that were seen since it was started.
    pub(super) fn other_ports(&self) -> Vec<u16> {
        crate::lock(&self.began.others).clone()
    }

    /// `; it listens on 5432`, with `asks` after it; empty when it listens on none.
    pub(super) fn others_said(&self, asks: &str) -> String {
        const MOST: usize = 4;
        let all = self.other_ports();
        let Some((first, rest)) = all.split_first() else {
            return String::new();
        };
        let mut said = format!("; it listens on {first}");
        for port in rest.iter().take(MOST - 1) {
            let _ = write!(said, ", {port}");
        }
        if all.len() > MOST {
            said.push_str(" and others");
        }
        said + asks
    }

    /// Its block names a port now that was open in its first start: that was finished, and is noted so. Whether it was.
    pub(super) fn is_put_right(&self, marks: &[Mark]) -> Result<bool, String> {
        let Some(run) = self.was_open(marks) else {
            return Ok(false);
        };
        self.first.was_whole(&self.all_its(), &run)?;
        Ok(true)
    }
}

#[cfg(test)]
#[path = "port_meant_tests.rs"]
mod tests;
