//! What a stack says of a container it shares with others: its own view, with the state folded in from the one place
//! that owns it, doze's own daemon for shared containers. The app and the CLI both read both daemons, and both fold
//! here; nothing else puts the two together.

use crate::{GoDuration, InstanceView, Snapshot};

/// The daemon that runs the shared containers, as last read.
#[derive(Debug, Clone, Copy)]
pub struct Owner<'a> {
    pub instances: &'a [InstanceView],
    /// How long a container of it sits idle before it sleeps, when the container does not say.
    pub idle_timeout: GoDuration,
}

impl<'a> From<&'a Snapshot> for Owner<'a> {
    fn from(s: &'a Snapshot) -> Owner<'a> {
        Owner {
            instances: &s.instances,
            idle_timeout: s.idle_timeout,
        }
    }
}

/// `view`, one stack's own, with what the owner says of the container: its state, its reason and every stack's
/// connections. `owner` is `None` while its daemon is not running: the state stays the word `shared`, which reads
/// "restarting". A view that is not of a shared container comes back as it was.
///
/// The stack's own error comes first: it says why this stack was started without the container, which its state, as good
/// as it may be for the others, would hide. The state is then the word `refused`.
///
/// Its memory and CPU are left out: they are not this stack's, and are shown once, in Containers.
#[must_use]
pub fn said(view: &InstanceView, owner: Option<Owner<'_>>) -> InstanceView {
    let mut out = view.clone();
    if view.shared.is_empty() {
        return out;
    }
    // Nothing the stack's own daemon might have said of these is a fact it owns.
    out.state = doze_display::SHARED_MARK.to_owned();
    (out.ram, out.cpu, out.conns) = (0, 0.0, 0);
    out.holders.clear();
    out.waits_for.clear();
    if !view.last_error.is_empty() {
        doze_display::REFUSED.clone_into(&mut out.state);
        return out;
    }
    let Some((owner, c)) = owner.and_then(|o| Some((o, container(o.instances, &view.shared)?)))
    else {
        return out;
    };
    out.state.clone_from(&c.state);
    out.disabled |= c.disabled;
    out.conns = c.conns;
    // A dependant there is no stack's business here; connections and what is done in the container are everybody's.
    out.holders = c
        .holders
        .iter()
        .filter(|h| matches!(h.kind.as_str(), "connection" | "session"))
        .cloned()
        .collect();
    out.started_at = c.started_at.clone();
    out.idle_since = c.idle_since.clone();
    out.idle_after = if c.idle_after.is_zero() {
        owner.idle_timeout
    } else {
        c.idle_after
    };
    out.last_error.clone_from(&c.last_error);
    (out.restart_count, out.restart_max) = (c.restart_count, c.restart_max);
    out.next_restart = c.next_restart.clone();
    out.checks.clone_from(&c.checks);
    out.container.clone_from(&c.container);
    out.waits_for.clone_from(&c.waits_for);
    if !(c.kept_asleep_by.is_empty() && c.kept_asleep_while.is_empty()) {
        out.kept_asleep_by.clone_from(&c.kept_asleep_by);
        out.kept_asleep_while.clone_from(&c.kept_asleep_while);
    }
    out.unserved = c.unserved;
    for p in &mut out.ports {
        let its = c.ports.iter().find(|o| o.name == p.name);
        p.unopened = its.map_or(0, |o| o.unopened);
    }
    if out.address.is_empty() {
        out.address.clone_from(&c.address);
    }
    out
}

/// The shared container called `name`, among the owner's. The name is all that tells two apart: two of them may run
/// one image.
#[must_use]
pub fn container<'a>(owner: &'a [InstanceView], name: &str) -> Option<&'a InstanceView> {
    owner.iter().find(|v| !name.is_empty() && v.name == name)
}

#[cfg(all(test, feature = "words"))]
#[path = "shared_tests.rs"]
mod tests;
