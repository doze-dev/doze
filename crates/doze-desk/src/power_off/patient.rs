//! A [`Machine`] that never keeps who asks it waiting: a disk, a daemon or an engine that hangs must not use up the
//! time that the others have to save their data.
#![allow(
    clippy::disallowed_methods,
    reason = "a look runs on a thread of its own, and nothing slow is done with a lock"
)]

use std::fmt;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use super::real::apart;
use super::{Machine, Part, Stack};

/// How long an answer is waited for. All of them take a millisecond or two; the look after this one has a late answer.
const WITHIN: Duration = Duration::from_millis(100);

/// `machine`, each question to it on a thread of its own: who asks has the answer, or after a moment the last one.
pub struct Patient<M> {
    machine: Arc<M>,
    stacks: Arc<Asked<Vec<Stack>>>,
    parts: Mutex<Vec<(Part, Arc<OfPart>)>>,
}

impl<M> fmt::Debug for Patient<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Patient").finish_non_exhaustive()
    }
}

/// What is asked about a part.
#[derive(Default)]
struct OfPart {
    ended: Arc<Asked<bool>>,
    waits_for: Arc<Asked<Vec<String>>>,
}

/// One question: its last answer, and whether it is being asked.
struct Asked<T> {
    now: Mutex<(Option<T>, bool)>,
    over: Condvar,
}

impl<T> Default for Asked<T> {
    fn default() -> Asked<T> {
        Asked {
            now: Mutex::new((None, false)),
            over: Condvar::new(),
        }
    }
}

impl<T: Clone + Send + 'static> Asked<T> {
    /// Asks `question` unless it is still being asked, and gives the last answer there is after a moment.
    fn ask(self: &Arc<Self>, question: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        if !std::mem::replace(&mut now.1, true) {
            let this = Arc::clone(self);
            let asked = apart(move || {
                let said = question();
                *this.now.lock().unwrap_or_else(PoisonError::into_inner) = (Some(said), false);
                this.over.notify_all();
            });
            // With no thread to be had nothing is asked: the next look tries again.
            now.1 = asked;
        }
        let waited = self.over.wait_timeout_while(now, WITHIN, |n| n.1);
        waited.unwrap_or_else(PoisonError::into_inner).0.0.clone()
    }
}

impl<M> Patient<M> {
    pub fn new(machine: M) -> Patient<M> {
        Patient {
            machine: Arc::new(machine),
            stacks: Arc::default(),
            parts: Mutex::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn machine(&self) -> &M {
        &self.machine
    }

    fn of(&self, part: &Part) -> Arc<OfPart> {
        let mut parts = self.parts.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, of)) = parts.iter().find(|(p, _)| p == part) {
            return Arc::clone(of);
        }
        let of = Arc::<OfPart>::default();
        parts.push((part.clone(), Arc::clone(&of)));
        of
    }
}

impl<M: Machine + Send + Sync + 'static> Machine for Patient<M> {
    fn stacks(&self) -> Option<Vec<Stack>> {
        let m = Arc::clone(&self.machine);
        self.stacks.ask(move || m.stacks().unwrap_or_default())
    }

    fn ask(&self, part: &Part) {
        let (m, p) = (Arc::clone(&self.machine), part.clone());
        if !apart(move || m.ask(&p)) {
            // Better to wait here than not to ask it.
            self.machine.ask(part);
        }
    }

    fn ended(&self, part: &Part) -> bool {
        let (m, p) = (Arc::clone(&self.machine), part.clone());
        self.of(part)
            .ended
            .ask(move || m.ended(&p))
            .unwrap_or(false)
    }

    fn waits_for(&self, part: &Part) -> Vec<String> {
        let (m, p) = (Arc::clone(&self.machine), part.clone());
        let said = self.of(part).waits_for.ask(move || m.waits_for(&p));
        said.unwrap_or_default()
    }
}
