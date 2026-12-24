//! What a stack says of a container it shares with others: its own view, with the state folded in from the one place
//! that owns it, doze's own daemon for shared containers. The app and the CLI both read both daemons, and both fold
//! here; nothing else puts the two together.

use crate::{GoDuration, InstanceView, Snapshot, UsedBy};
pub use doze_display::SHARED_MARK;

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

/// The stack whose view it is: its name, and its project's folder, which is what tells two of one name apart.
#[derive(Debug, Clone, Copy)]
pub struct Me<'a> {
    pub stack: &'a str,
    pub dir: &'a str,
}

/// `view`, one stack's own, with what the owner says of the container: its state, its reason, every stack's
/// connections, and in `used_by` this stack's part alone. `owner` is `None` while its daemon is not running: the state
/// stays the word `shared`, which reads "restarting". A view that is not of a shared container comes back as it was.
///
/// Its memory and CPU are left out: they are not this stack's, and are shown once, in Containers.
#[must_use]
pub fn said(view: &InstanceView, me: Me<'_>, owner: Option<Owner<'_>>) -> InstanceView {
    let mut out = view.clone();
    if view.shared.is_empty() {
        return out;
    }
    // Nothing the stack's own daemon might have said of these is a fact it owns.
    out.state = doze_display::SHARED_MARK.to_owned();
    (out.ram, out.cpu, out.conns) = (0, 0.0, 0);
    out.holders.clear();
    out.used_by = vec![UsedBy {
        stack: me.stack.to_owned(),
        dir: me.dir.to_owned(),
        ..UsedBy::default()
    }];
    let Some((owner, c)) = owner.and_then(|o| Some((o, container(o.instances, &view.shared)?)))
    else {
        return out;
    };
    if let Some(mine) = part(&c.used_by, me) {
        out.used_by = vec![mine.clone()];
    }
    out.state.clone_from(&c.state);
    out.disabled |= c.disabled;
    out.conns = c.conns;
    // A dependant there is no stack's business here; connections are everybody's.
    out.holders = c
        .holders
        .iter()
        .filter(|h| h.kind == "connection")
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
    if out.address.is_empty() {
        out.address.clone_from(&c.address);
    }
    out
}

/// The shared container of `image`, among the owner's.
#[must_use]
pub fn container<'a>(owner: &'a [InstanceView], image: &str) -> Option<&'a InstanceView> {
    owner.iter().find(|v| same_image(&v.run, image))
}

/// The two are one image: `postgres:18`, `library/postgres:18` and `docker.io/library/postgres:18` are, and no tag is
/// `latest`.
#[must_use]
pub fn same_image(a: &str, b: &str) -> bool {
    let short = |r: &str| {
        let r = r.strip_prefix("docker.io/").unwrap_or(r);
        let r = r.strip_prefix("library/").unwrap_or(r);
        let tagged = r
            .rsplit('/')
            .next()
            .is_some_and(|n| n.contains(':') || n.contains('@'));
        if tagged {
            r.to_owned()
        } else {
            format!("{r}:latest")
        }
    };
    !a.is_empty() && short(a) == short(b)
}

/// This stack's part. By its folder; by its name only against a record that has no folder.
fn part<'a>(used_by: &'a [UsedBy], me: Me<'_>) -> Option<&'a UsedBy> {
    used_by.iter().find(|u| {
        if u.dir.is_empty() || me.dir.is_empty() {
            u.stack == me.stack
        } else {
            u.dir == me.dir
        }
    })
}

#[cfg(all(test, feature = "words"))]
#[path = "shared_tests.rs"]
mod tests;
