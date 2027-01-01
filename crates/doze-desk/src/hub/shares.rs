//! The containers several stacks share. A daemon of doze's own runs them, and a person is never shown it as a stack:
//! this is the one place that takes it out of the list ([`Hub::stacks`]), folds what it says into each stack that
//! uses one of its containers, and hands it to the pages that show it (Containers, Home's memory and Recent).

use super::{Hub, Inner, running_view};
use crate::changed::{Batch, Parts};
use crate::stack::lock;
use crate::view::StackView;
use doze_control::GoDuration;
use doze_control::shared::{Owner, Stands, said};
use doze_projects::StackKey;
use std::collections::BTreeSet;
use std::sync::Arc;

impl Inner {
    /// Whether `key` is doze's own daemon for the shared containers, which no list of stacks has.
    pub(super) fn is_hidden(&self, key: &StackKey) -> bool {
        self.owner_key.as_ref() == Some(key)
    }

    /// That daemon as last seen; while it does not run, what the record has (`hub::keeper`), as one that does not.
    pub(super) fn owner(&self) -> Option<StackView> {
        let said = match self.stacks.get(self.owner_key.as_ref()?) {
            Some(s) => running_view(s, &|k| self.acting.contains(k)),
            None => self.owner_on_record()?,
        };
        Some(self.with_last_words(said))
    }
}

/// `view` with each container it shares said as the owner says it, or as that one stands while it says nothing.
pub(super) fn folded(
    mut view: StackView,
    (owner, stands): &(Option<StackView>, Stands),
) -> StackView {
    if view.instances.iter().all(|v| v.shared.is_empty()) {
        return view;
    }
    let idle_timeout = owner.as_ref().map(|o| o.idle_timeout);
    let owner = Owner {
        stands,
        instances: owner.as_ref().map_or(&[], |o| &o.instances),
        idle_timeout: GoDuration::from_std(idle_timeout.unwrap_or_default()),
    };
    let all = view.instances.iter();
    view.instances = Arc::new(all.map(|v| said(v, view.running, owner)).collect());
    view
}

/// The folders of the projects that use what `owner` runs.
pub(super) fn users_of(owner: &StackView) -> BTreeSet<String> {
    let used = owner.instances.iter().flat_map(|v| &v.used_by);
    used.map(|p| p.dir.clone()).collect()
}

impl Hub {
    /// Whether that daemon is found already.
    pub(super) fn follows_owner(&self) -> bool {
        let inner = lock(&self.shared.inner);
        let key = inner.owner_key.as_ref();
        key.is_some_and(|k| inner.stacks.contains_key(k))
    }

    /// doze's own daemon for the shared containers, as a view of its containers, journal and meters; while it does
    /// not run, of what the record has of them (`running` is false then). It is in no list of stacks.
    #[must_use]
    pub fn sharing(&self) -> Option<StackView> {
        let mut owner = lock(&self.shared.inner).owner()?;
        let dirs = users_of(&owner).into_iter();
        owner.folders = dirs.map(|d| (d.clone(), self.folder(&d))).collect();
        Some(owner)
    }

    /// `batch`, with what changed in the shared containers said as a change of each stack that uses one too: its page
    /// shows their state.
    #[must_use]
    pub fn spread(&self, batch: &Batch) -> Batch {
        let mut out = batch.clone();
        let inner = lock(&self.shared.inner);
        let moved = inner
            .owner_key
            .as_ref()
            .map(|k| batch.parts(k))
            .unwrap_or_default();
        // Its daemon coming or going is a change of its containers' state; a meters frame moves only their connections.
        let state = Parts::INSTANCES | Parts::CONN | Parts::META;
        let said = if moved.intersects(state) || batch.hub.contains(Parts::LIST) {
            Parts::INSTANCES
        } else if moved.contains(Parts::STATS) {
            Parts::STATS
        } else {
            return out;
        };
        for (key, s) in &inner.stacks {
            if s.with_state(|st| st.view.instances.iter().any(|v| !v.shared.is_empty())) {
                *out.stacks.entry(key.clone()).or_default() |= said;
            }
        }
        out
    }
}
