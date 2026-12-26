//! Work under way on an instance (an add, a change, a reset, a removal): who holds the name while it lasts, and whether
//! the instance is out of the run for the work alone, though nobody turned it off.

use crate::hold::Holds;
use crate::{Daemon, lock};
use doze_order::Keyed;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

/// What is done to an instance by whoever holds its name.
#[derive(Debug, Clone)]
struct Work {
    /// As the refusal of the next one says it: "reset".
    doing: &'static str,
    /// Who does it, when somebody else than this daemon does: `doze backup, pid 123`.
    by: String,
    /// The word of its hold (`crate::hold`).
    word: String,
    /// The instance is on, and out of the run while the work lasts ([`Claim::keeps_off`]).
    keeps_off: bool,
}

impl Work {
    /// `"db" is being restored by doze restore, pid 123`. `left`: what doze does, when that one is gone.
    fn said(&self, name: &str, left: Option<&str>) -> String {
        match (left, self.by.is_empty()) {
            (Some(does), _) => format!("doze is {does} of {name:?}"),
            (None, true) => format!("{name:?} is being {}", self.doing),
            (None, false) => format!("{name:?} is being {} by {}", self.doing, self.by),
        }
    }
}

/// The work under way, one at a time for each name.
#[derive(Debug, Clone, Default)]
pub(crate) struct Works(Arc<Mutex<BTreeMap<String, Work>>>);

impl Works {
    /// What is done to each name now, for a person: `"db" is being reset`.
    pub(crate) fn said(&self, holds: &Holds) -> Vec<String> {
        let all = lock(&self.0);
        let said = all.iter().map(|(n, w)| w.said(n, holds.left(&w.word)));
        said.collect()
    }

    /// What doze does for each name whose holder is gone.
    fn left(&self, holds: &Holds) -> BTreeMap<String, &'static str> {
        let all = lock(&self.0);
        let held = all.iter().filter(|(_, w)| !w.word.is_empty());
        held.filter_map(|(n, w)| Some((n.clone(), holds.left(&w.word)?)))
            .keyed()
    }

    fn kept_off(&self) -> BTreeSet<String> {
        let all = lock(&self.0);
        let kept = all.iter().filter(|(_, w)| w.keeps_off);
        kept.map(|(name, _)| name.clone()).collect()
    }
}

/// What work keeps out of the run, for a view of instances that are read from the engine after this is made. The work
/// may begin or end around that reading, so it is looked at before and after.
#[derive(Debug, Default)]
pub(crate) struct KeptOff {
    before: BTreeSet<String>,
    works: Works,
    left: BTreeMap<String, &'static str>,
}

impl KeptOff {
    /// `name`, which the engine has off, is out of the run for work on it, and nobody turned it off.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.before.contains(name) || lock(&self.works.0).get(name).is_some_and(|w| w.keeps_off)
    }

    /// Who outside this daemon keeps `name` asleep; empty: nobody does.
    pub(crate) fn by(&self, name: &str) -> String {
        let all = lock(&self.works.0);
        all.get(name).map(|w| w.by.clone()).unwrap_or_default()
    }

    /// What doze does before `name` wakes, when who kept it asleep is gone, or was before this daemon started.
    pub(crate) fn left(&self, name: &str) -> Option<&'static str> {
        self.left.get(name).copied()
    }

    /// The word of the hold that keeps `name` asleep; empty: none does.
    pub(crate) fn word(&self, name: &str) -> String {
        let all = lock(&self.works.0);
        all.get(name).map(|w| w.word.clone()).unwrap_or_default()
    }
}

/// An add, change, reset or remove holding one instance name; dropping it lets the next one in.
pub(crate) struct Claim {
    d: Daemon,
    name: String,
}

impl Daemon {
    /// Holds `name` for an add, change, reset or remove; `doing` is what holds it, as the refusal of the next one
    /// says it ("reset"). `Err` says what is changing it now.
    pub(crate) fn claim(&self, name: &str, doing: &'static str) -> Result<Claim, String> {
        let mut all = lock(&self.inner.works.0);
        if let Some(now) = all.get(name) {
            let left = self.inner.holds.left(&now.word);
            let what = if left.is_some() { "" } else { "instance " };
            return Err(format!(
                "{what}{} right now, so it cannot be {doing}; try again when that ends",
                now.said(name, left)
            ));
        }
        let work = Work {
            doing,
            by: String::new(),
            word: String::new(),
            keeps_off: false,
        };
        all.insert(name.to_owned(), work);
        drop(all);
        Ok(Claim {
            d: self.clone(),
            name: name.to_owned(),
        })
    }

    pub(crate) fn kept_off(&self) -> KeptOff {
        let mut left = self.inner.works.left(&self.inner.holds);
        for name in crate::restores::put_back_now(self) {
            left.insert(name, doze_backup::PUTTING_BACK);
        }
        KeptOff {
            before: self.inner.works.kept_off(),
            works: self.inner.works.clone(),
            left,
        }
    }
}

impl Claim {
    pub(crate) fn is_of(&self, name: &str) -> bool {
        self.name == name
    }

    /// Somebody outside this daemon does it, by a hold with that word.
    pub(crate) fn is_by(&self, (who, word): (&str, &str)) {
        if let Some(work) = lock(&self.d.inner.works.0).get_mut(&self.name) {
            who.clone_into(&mut work.by);
            word.clone_into(&mut work.word);
        }
    }

    /// The work turns the instance off for as long as it lasts, though it is on: whoever looks meanwhile is not told
    /// that somebody turned it off. Said before it is turned off.
    pub(crate) fn keeps_off(&self) {
        if let Some(work) = lock(&self.d.inner.works.0).get_mut(&self.name) {
            work.keeps_off = true;
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let was = lock(&self.d.inner.works.0).remove(&self.name);
        if was.is_some_and(|w| w.keeps_off) {
            // Work that failed may leave it off, and that is said from now on.
            self.d.engine().nudge();
        }
    }
}
