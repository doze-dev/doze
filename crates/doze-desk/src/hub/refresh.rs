//! Finding stacks: running ones by their control sockets, stopped ones by their project records (Go `Refresh`).
#![allow(clippy::disallowed_methods, reason = "the hub's discovery thread")]

use super::folders::{Folders, Reader};
use super::shares::users_of;
use super::{Hub, Inner, Shared};
use crate::changed::{Changed, Parts};
use crate::stack::{Stack, Wanted, lock};
use crate::still_runs::StillRuns;
use doze_control::Topic;
use doze_projects::{Project, StackKey};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

impl Hub {
    /// Looks once for stacks that appeared or went away. [`Hub::start`] calls it on its interval; a verb's caller
    /// calls it after, so the list is right at once.
    pub fn refresh(&self) {
        crate::drawing::not_here("doze's home is read");
        let home = self.shared.o.home.clone();
        let left = lock(&self.shared.inner).still_runs.clone();
        // A socket that outlived its daemon (it was killed, or the machine restarted) is left out: the stack is
        // stopped, not "not answering".
        let running = doze_projects::running(&home);
        let mut records = doze_projects::list(&home);
        super::missed::look(&home, &mut records);
        let seen: BTreeSet<StackKey> = running.iter().map(|r| r.key.clone()).collect();
        let mut changes = Vec::new();
        let mut list = self.read_record(seen.contains(&doze_projects::shared::key(&home)));
        let mut inner = lock(&self.shared.inner);
        inner.owner_key = Some(doze_projects::shared::key(&home));
        inner.forget_gone();
        for r in running {
            inner.runs_again(&r.key, &left);
            // Another pid on the socket is a new daemon (a restart quicker than a look): it is followed afresh, so
            // its connection starts at Connecting, not at the last one's Down. Not when its follower has found the new one
            // by itself: that would throw away what it says, and every row would read "restarting" once more.
            let replaced = inner.stacks.get_mut(&r.key).is_some_and(|s| {
                let found = s.with_state(|st| std::mem::take(&mut st.back)) && s.is_live();
                let other = matches!((s.pid, r.pid), (Some(a), Some(b)) if a != b);
                if other && found {
                    s.pid = r.pid;
                }
                other && !found
            });
            if replaced || !inner.stacks.contains_key(&r.key) {
                let mut stack = self.spawn(&inner, &r.key, &r.socket);
                stack.pid = r.pid;
                inner.stacks.insert(r.key.clone(), stack);
                if replaced {
                    changes.push(Changed::stack(&r.key, Parts::CONN | Parts::META));
                } else {
                    list = true;
                }
            } else if let Some(s) = inner.stacks.get_mut(&r.key) {
                s.pid = s.pid.or(r.pid);
            }
        }
        // A loss is counted once it lasts (crate::LOST_AFTER): say so when it turns, so the pages and Needs you
        // hear of it then, not at the follower's next retry.
        changes.extend(inner.losses(self.shared.o.clock.now()));
        // The socket is gone: the daemon exited and cleaned up. What it last showed is dropped with it (its
        // thread stops); the record shows it as stopped.
        let before = inner.stacks.len();
        inner.stacks.retain(|k, _| seen.contains(k));
        list |= inner.stacks.len() != before;
        let mut stopped = BTreeMap::new();
        for p in records {
            let key = StackKey::new(p.dir());
            match inner.stacks.get(&key) {
                Some(s) => changes.push(Changed::stack(&key, s.set_record(&p.last_set))),
                None => {
                    stopped.insert(key, p);
                }
            }
        }
        list |= !inner.refreshed || !same(&stopped, &inner.stopped);
        inner.stopped = stopped;
        inner.refreshed = true;
        drop(inner);
        changes.extend(list.then(Changed::list));
        changes.extend(self.look_names());
        for c in changes {
            self.changed(c);
        }
        self.ask_the_quiet();
        #[cfg(unix)]
        super::quiet::ask_the_engine(&self.shared);
        self.look_folders();
        crate::palette::clients::look();
    }

    /// Has the projects' folders read again when that is due: each look while the window shows, as an edit to a
    /// doze.hcl is said on its page, and now and then while it does not.
    pub(super) fn look_folders(&self) {
        let mut inner = lock(&self.shared.inner);
        let since = inner.folders_at.map(|at| at.elapsed());
        if inner.hidden && since.is_some_and(|t| t < HIDDEN_LOOK) {
            return;
        }
        inner.folders_at = Some(std::time::Instant::now());
        let owner = inner.owner();
        let running = inner.stacks.values().map(|s| s.view().dir);
        let dirs: HashSet<PathBuf> = running
            .chain(inner.stopped.values().map(dir_of))
            .chain(owner.iter().flat_map(users_of))
            .map(PathBuf::from)
            .filter(|d| d.is_absolute())
            .collect();
        drop(inner);
        self.shared.folders.keep(&dirs);
        self.shared.folders.look(dirs);
    }

    /// Starts following a stack that appeared, streaming what pages already watch.
    pub(super) fn spawn(&self, inner: &Inner, key: &StackKey, socket: &Path) -> Stack {
        let shown: Vec<String> = inner
            .consoles
            .get(key)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        let client = (self.shared.o.dial)(key, socket);
        Stack::start(key.clone(), client, wanted(inner, key), &shown, self.ctx())
    }
}

impl Inner {
    /// The stack `key` runs: what its last stop left is no matter any more. Not when that stop ended after the look began
    /// (`left` is from before it): the look may have seen the daemon that it stopped.
    fn runs_again(&mut self, key: &StackKey, left: &BTreeMap<StackKey, Arc<StillRuns>>) {
        let same = |now: &Arc<StillRuns>| left.get(key).is_some_and(|l| Arc::ptr_eq(l, now));
        if self.still_runs.get(key).is_some_and(same) {
            self.still_runs.remove(key);
        }
    }

    /// The stacks whose loss turned since the last look: it counts by now, or it is time to offer to end the daemon.
    fn losses(&mut self, now: std::time::SystemTime) -> Vec<Changed> {
        let mut turned = Vec::new();
        for (k, s) in &mut self.stacks {
            let lost = s.with_state(|st| {
                let link = &st.view.link;
                (link.lost(now), link.lost_for(now, crate::OFFER_AFTER))
            });
            if lost != s.lost_seen {
                s.lost_seen = lost;
                turned.push(Changed::stack(k, Parts::CONN));
            }
        }
        turned
    }
}

/// How often the projects' folders are read again while no window shows: for the menu bar's word of one that is gone.
const HIDDEN_LOOK: Duration = Duration::from_secs(30);

/// The project's folder.
pub(super) fn dir_of(p: &Project) -> String {
    let dir = Path::new(&p.config).parent();
    dir.map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The projects' folders of the hub `of`: one that reads otherwise than before changes the stacks in it.
pub(super) fn folders(by: Reader, of: Weak<Shared>) -> Arc<Folders> {
    Folders::new(by, move |dir| {
        let Some(shared) = of.upgrade() else { return };
        let hub = Hub { shared };
        let here: Vec<StackKey> = {
            let inner = lock(&hub.shared.inner);
            let running = inner.stacks.iter().map(|(k, s)| (k, s.view().dir));
            let stopped = inner.stopped.iter().map(|(k, p)| (k, dir_of(p)));
            let all = running.chain(stopped);
            all.filter(|(_, d)| Path::new(d) == dir)
                .map(|(k, _)| k.clone())
                .collect()
        };
        // A project the app has no stack of uses a shared container.
        if here.is_empty() {
            hub.changed(Changed::list());
        }
        for key in here {
            hub.changed(Changed::stack(&key, Parts::META));
        }
    })
}

/// What pages watch of `key` now.
pub(super) fn wanted(inner: &Inner, key: &StackKey) -> Wanted {
    let n = |t: Topic| {
        inner
            .wants
            .get(key)
            .and_then(|m| m.get(&t))
            .copied()
            .unwrap_or(0)
    };
    let glances = inner.glances.get(key).copied().unwrap_or(0);
    Wanted {
        stats: !inner.hidden && (n(Topic::Stats) > 0 || glances > 0),
        // A page's meters come every second; Home's glance alone asks for one reading every GLANCE_EVERY.
        stats_every: (n(Topic::Stats) == 0).then_some(super::GLANCE_EVERY),
        // Logs keep coming while hidden: the pages read the hub's ring (Go fetched its window again), so a line said
        // meanwhile must be in it.
        logs: n(Topic::Logs) > 0,
        keep_logs: n(Topic::Logs) > 0 || !inner.hidden,
    }
}

/// The same projects, down for the same reasons.
fn same(a: &BTreeMap<StackKey, Project>, b: &BTreeMap<StackKey, Project>) -> bool {
    let shown = |m: &BTreeMap<StackKey, Project>| -> Vec<_> {
        let all = m
            .iter()
            .map(|(k, p)| (k.clone(), p.not_back().map(str::to_owned)));
        all.collect()
    };
    a.len() == b.len() && shown(a) == shown(b)
}

#[cfg(test)]
mod tests {
    use super::{Inner, wanted};
    use doze_control::Topic;
    use doze_projects::StackKey;

    /// A glance alone streams stats at its slower rate; a page's watch takes them to every second; a hidden window
    /// streams none.
    #[test]
    fn a_glance_asks_for_slower_stats_and_a_page_wins() {
        let k = StackKey::new("/h/projects/shop");
        let mut inner = Inner::default();
        let w = wanted(&inner, &k);
        assert!(!w.stats);
        inner.glances.insert(k.clone(), 1);
        let w = wanted(&inner, &k);
        assert_eq!(
            (w.stats, w.stats_every),
            (true, Some(super::super::GLANCE_EVERY))
        );
        inner
            .wants
            .entry(k.clone())
            .or_default()
            .insert(Topic::Stats, 1);
        let w = wanted(&inner, &k);
        assert_eq!((w.stats, w.stats_every), (true, None));
        inner.hidden = true;
        assert!(!wanted(&inner, &k).stats);
    }
}
