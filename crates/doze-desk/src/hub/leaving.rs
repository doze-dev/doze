//! A shared container this app is deleting keeps its last word until it is gone: on the way its daemon turns it off, and a
//! row that says "off" for a moment says something nobody asked for.

use super::Hub;
use crate::changed::{Changed, Parts};
use crate::stack::lock;
use crate::view::StackView;
use doze_control::InstanceView;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long after the answer the daemon's list may still have it: past that, what the list says is so.
const GOES_WITHIN: Duration = Duration::from_secs(1);

/// One of them, as it was when its delete was asked for.
#[derive(Debug, Clone)]
pub(super) struct Leaving {
    was: InstanceView,
    /// Set once its delete is done.
    until: Option<Instant>,
}

impl super::Inner {
    /// `owner` with the last word of each that is being deleted.
    pub(super) fn with_last_words(&self, mut owner: StackView) -> StackView {
        let now = Instant::now();
        let held = |v: &InstanceView| {
            let l = self.leaving.get(&v.name)?;
            l.until.is_none_or(|t| now < t).then(|| l.was.clone())
        };
        if owner.instances.iter().any(|v| held(v).is_some()) {
            let all = owner.instances.iter();
            owner.instances = Arc::new(all.map(|v| held(v).unwrap_or_else(|| v.clone())).collect());
        }
        owner
    }

    /// Lets go of those whose time is over.
    pub(super) fn forget_gone(&mut self) {
        let now = Instant::now();
        self.leaving.retain(|_, l| l.until.is_none_or(|t| now < t));
    }
}

impl Hub {
    /// Runs `delete` of the shared container `was`, which says what it says now until it is gone, or until `delete` fails.
    pub(super) fn leaving<T, E>(
        &self,
        was: &InstanceView,
        delete: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let name = was.name.clone();
        let held = Leaving {
            was: was.clone(),
            until: None,
        };
        lock(&self.shared.inner).leaving.insert(name.clone(), held);
        let done = delete();
        let mut inner = lock(&self.shared.inner);
        if done.is_err() {
            inner.leaving.remove(&name);
        } else if let Some(l) = inner.leaving.get_mut(&name) {
            l.until = Some(Instant::now() + GOES_WITHIN);
        }
        let key = inner.owner_key.clone();
        drop(inner);
        if let Some(key) = key {
            self.changed(Changed::stack(&key, Parts::INSTANCES));
        }
        done
    }
}
