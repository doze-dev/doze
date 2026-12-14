//! What a container was asked to do and has not done yet: its row's state word and its page's button say
//! `stopping…`, `starting…` or `restarting…` from the press until the engine's events move it there, or until
//! [`LIMIT_MS`] has passed, when the failure path speaks. The asked-for state is kept here, beside the engine's fold
//! and never in it: the fold is what the engine said, one owner per fact; this is only what the person asked, as a
//! stack's [`Busy`] is kept beside its daemon's word (`act::stack`). A Compose project's Start all, Stop all and
//! Restart all press each member and the group, so its buttons say the same words.

use std::collections::BTreeMap;

use doze_containers_client::control::{ContainerPhase, ContainerView};

use super::tab::{ContainerPage, ListPage};
use crate::act::Busy;

/// How long an ask may go unanswered by the engine's events before it is said to have failed.
pub const LIMIT_MS: u64 = 30_000;

/// One container's ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Asked {
    busy: Busy,
    /// When it last started, as the engine said at the press: a restart is done once this moves.
    started_ms: Option<u64>,
    /// When the ask went (the press, or its turn in a group's run); none while it waits for its turn, when no
    /// clock runs.
    at_ms: Option<u64>,
}

/// What the person asked and the engine has not yet shown done: by container, and by Compose project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pending {
    asked: BTreeMap<String, Asked>,
    groups: BTreeMap<String, (Busy, Vec<String>)>,
}

/// How an ask ended, as [`Pending::settle`] found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Settled {
    /// The engine's events show it done (or the container is gone).
    Done(String),
    /// [`LIMIT_MS`] passed with nothing to show for it.
    Late { name: String, busy: Busy },
}

impl Settled {
    /// What the failure path says of a late one: `web did not stop within 30 s: the engine has not said it
    /// stopped.`; nothing for one done.
    #[must_use]
    pub fn said(&self) -> Option<String> {
        let Settled::Late { name, busy } = self else {
            return None;
        };
        let (verb, done) = match busy {
            Busy::Starting => ("start", "it started"),
            Busy::Stopping => ("stop", "it stopped"),
            Busy::Restarting => ("restart", "it started again"),
            // Never pressed: a remove waits behind the Undo bar instead.
            Busy::Removing => ("go", "it is gone"),
        };
        let secs = LIMIT_MS / 1000;
        Some(format!(
            "{name} did not {verb} within {secs} s: the engine has not said {done}."
        ))
    }
}

/// Whether the engine's word on `c` shows `a` done.
fn done(a: &Asked, c: &ContainerView) -> bool {
    let restarted = c.started_ms.is_some() && c.started_ms != a.started_ms;
    match a.busy {
        Busy::Starting => {
            restarted || matches!(c.phase, ContainerPhase::Running | ContainerPhase::Waking)
        }
        Busy::Stopping => matches!(c.phase, ContainerPhase::Exited | ContainerPhase::Created),
        Busy::Restarting => restarted,
        Busy::Removing => false,
    }
}

impl Pending {
    /// The person pressed `busy` on `c`. `false` when `c` is already under way, so that a second press (or a
    /// double click) asks the engine nothing more and keeps the first press's clock.
    pub fn press(&mut self, c: &ContainerView, busy: Busy, now_ms: u64) -> bool {
        self.mark_asked(c, busy, Some(now_ms))
    }

    fn mark_asked(&mut self, c: &ContainerView, busy: Busy, at_ms: Option<u64>) -> bool {
        if self.asked.contains_key(&c.name) {
            return false;
        }
        let started_ms = c.started_ms;
        self.asked.insert(
            c.name.clone(),
            Asked {
                busy,
                started_ms,
                at_ms,
            },
        );
        true
    }

    /// A project's button: `busy` on the group `key`, each member with its own (a restart's stopped members
    /// start). Each waits for its turn with no clock running ([`Pending::sent`] starts it). Says which members it
    /// pressed: none when the group is under way already, and not a member already under way on its own, whose
    /// first press keeps its ask and its clock.
    pub fn press_group(
        &mut self,
        key: &str,
        busy: Busy,
        members: &[(&ContainerView, Busy)],
    ) -> Vec<String> {
        if self.groups.contains_key(key) {
            return Vec::new();
        }
        let pressed: Vec<String> = members
            .iter()
            .filter(|(c, b)| self.mark_asked(c, *b, None))
            .map(|(c, _)| c.name.clone())
            .collect();
        if !pressed.is_empty() {
            self.groups.insert(key.to_owned(), (busy, pressed.clone()));
        }
        pressed
    }

    /// `name`'s ask has just gone to the engine (its turn in a group's run): its clock starts now, and again at a
    /// restart's start.
    pub fn sent(&mut self, name: &str, now_ms: u64) {
        if let Some(a) = self.asked.get_mut(name) {
            a.at_ms = Some(now_ms);
        }
    }

    /// The engine refused `name`'s ask: it is no longer under way (the refusal says why).
    pub fn refused(&mut self, name: &str) {
        self.asked.remove(name);
        self.forget_groups();
    }

    /// What `name` is doing, if it was asked.
    #[must_use]
    pub fn busy(&self, name: &str) -> Option<Busy> {
        self.asked.get(name).map(|a| a.busy)
    }

    /// What the group `key` is doing, if its button was pressed.
    #[must_use]
    pub fn group(&self, key: &str) -> Option<Busy> {
        self.groups.get(key).map(|(b, _)| *b)
    }

    /// Nothing is under way.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.asked.is_empty()
    }

    /// When the next ask runs out of time, if one is under way.
    #[must_use]
    pub fn next_due(&self) -> Option<u64> {
        self.asked
            .values()
            .filter_map(|a| a.at_ms)
            .map(|at| at + LIMIT_MS)
            .min()
    }

    /// Reads the engine's word on each ask as of `now_ms`: done ones and late ones leave; a group leaves with its
    /// last member. Says what left, in name order.
    pub fn settle(&mut self, containers: &[ContainerView], now_ms: u64) -> Vec<Settled> {
        let mut out = Vec::new();
        self.asked.retain(|name, a| {
            let gone = match containers.iter().find(|c| c.name == *name) {
                None => Some(Settled::Done(name.clone())),
                Some(c) if done(a, c) => Some(Settled::Done(name.clone())),
                Some(_)
                    if a.at_ms
                        .is_some_and(|at| now_ms.saturating_sub(at) >= LIMIT_MS) =>
                {
                    Some(Settled::Late {
                        name: name.clone(),
                        busy: a.busy,
                    })
                }
                Some(_) => None,
            };
            let keep = gone.is_none();
            out.extend(gone);
            keep
        });
        self.forget_groups();
        out
    }

    fn forget_groups(&mut self) {
        let asked = &self.asked;
        self.groups
            .retain(|_, (_, names)| names.iter().any(|n| asked.contains_key(n)));
    }

    /// The list as it shows the asks: each asked row's state word, each pressed project's buttons.
    pub fn mark(&self, page: &mut ListPage) {
        for g in &mut page.groups {
            if let Some(p) = &mut g.project {
                p.busy = self.group(&g.key);
            }
            for r in &mut g.rows {
                r.doing = self.busy(&r.name).map_or("", Busy::doing);
            }
        }
    }

    /// A container's page as it shows its ask: its button and its pill say what it is doing (`stopping…`, the
    /// cool dot), so the pill does not still say `awake` beside `Stopping…`.
    pub fn mark_page(&self, page: &mut ContainerPage) {
        page.busy = self.busy(&page.page.name);
        if let Some(b) = page.busy {
            b.doing().clone_into(&mut page.pill);
            page.dot = "b";
        }
    }
}

#[cfg(test)]
#[path = "pending_tests.rs"]
mod tests;
