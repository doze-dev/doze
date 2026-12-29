//! The machine's files, watched rather than read on a timer (machine.md rows 11–12, containers.md row 4): names'
//! state (what doctor's verdicts rest on), where docker points, and the update check's answer. One thread waits on
//! the folders that hold them ([`doze_os::fs::Watches`]); when a wake leaves one of them looking different, the hub
//! says [`Parts::MACHINE`], [`Parts::DOCKER`] or [`Parts::NEWEST`], and the pages read that again. A wake that changed
//! none of them (another file in the same folder) says nothing.
//!
//! What lives only in a process (whether the network daemon runs) is not on disk to watch: the app asks doctor again
//! when its window comes back into use, not on a clock.
#![allow(clippy::disallowed_methods, reason = "the hub's machine thread")]

use super::{Hub, Shared};
use crate::changed::{Changed, Parts};
use doze_os::fs::{Watch, Watches};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, SystemTime};

/// Where a system that cannot notify looks again (Linux, Windows): a few file reads, no program run.
const POLL: Duration = Duration::from_secs(30);
/// Where a system notifies, the wait still ends this often, so a hub that is gone lets its thread go.
const IDLE: Duration = Duration::from_secs(3600);

/// The files and folders the hub watches, by what a change to them means.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spots {
    /// Names' machine state ([`doze_names::machine_spots`]): doctor's verdicts may have moved.
    pub machine: Vec<PathBuf>,
    /// Where docker points ([`doze_containers_cli::docker_spots`]).
    pub docker: Vec<PathBuf>,
    /// The update check's state file (doze-cli `update::FILE`, under the doze home).
    pub newest: Vec<PathBuf>,
}

impl Spots {
    /// This machine's, for the doze home `home`, in this process's environment; `newest` is the caller's to name.
    #[must_use]
    pub fn here(home: &Path) -> Spots {
        let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
        Spots {
            machine: doze_names::machine_spots(home),
            docker: doze_containers_cli::docker_spots(&var),
            newest: Vec::new(),
        }
    }

    fn all(&self) -> impl Iterator<Item = &PathBuf> {
        self.machine.iter().chain(&self.docker).chain(&self.newest)
    }

    /// The folders to wait on: a file's folder, and a folder itself (one not made yet is waited on through its
    /// parent, by [`Watches`]).
    fn folders(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        for s in self.all() {
            let dir = match std::fs::symlink_metadata(s) {
                Ok(m) if m.is_dir() => s.clone(),
                Ok(_) => s.parent().map_or_else(|| s.clone(), Path::to_path_buf),
                Err(_) => s.clone(),
            };
            if !out.contains(&dir) {
                out.push(dir);
            }
        }
        out
    }
}

/// How a spot looks: enough to tell a change, never its content.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Look {
    Missing,
    File(Option<SystemTime>, u64),
    Link(PathBuf),
    Dir(Vec<(OsString, Option<SystemTime>, u64)>),
}

fn look(p: &Path) -> Look {
    let Ok(m) = std::fs::symlink_metadata(p) else {
        return Look::Missing;
    };
    if m.file_type().is_symlink() {
        return Look::Link(std::fs::read_link(p).unwrap_or_default());
    }
    if !m.is_dir() {
        return Look::File(m.modified().ok(), m.len());
    }
    let mut entries: Vec<_> = std::fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((e.file_name(), m.modified().ok(), m.len()))
        })
        .collect();
    entries.sort();
    Look::Dir(entries)
}

/// How every spot looked, by kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Seen([Vec<Look>; 3]);

impl Seen {
    pub(crate) fn read(s: &Spots) -> Seen {
        let all = |v: &[PathBuf]| v.iter().map(|p| look(p)).collect();
        Seen([all(&s.machine), all(&s.docker), all(&s.newest)])
    }

    /// What moved between `self` and `now`.
    pub(crate) fn moved(&self, now: &Seen) -> Parts {
        let [m, d, n] = &self.0;
        let [m2, d2, n2] = &now.0;
        let mut p = Parts::NONE;
        for (was, is, part) in [
            (m, m2, Parts::MACHINE),
            (d, d2, Parts::DOCKER),
            (n, n2, Parts::NEWEST),
        ] {
            if was != is {
                p |= part;
            }
        }
        p
    }
}

/// Starts the thread that watches `spots` for the hub.
pub(super) fn start(shared: &Arc<Shared>, spots: Spots) {
    let weak = Arc::downgrade(shared);
    let _ = std::thread::Builder::new()
        .name("doze-desk machine".into())
        .spawn(move || run(&weak, &spots));
}

fn run(weak: &Weak<Shared>, spots: &Spots) {
    let Ok(mut w) = Watches::new(&spots.folders()) else {
        return;
    };
    let every = if Watch::notifies() { IDLE } else { POLL };
    let mut seen = Seen::read(spots);
    loop {
        if w.wait(every).is_err() {
            std::thread::sleep(POLL);
        }
        let Some(shared) = weak.upgrade() else {
            return;
        };
        let now = Seen::read(spots);
        let parts = seen.moved(&now);
        seen = now;
        if !parts.is_empty() {
            Hub { shared }.changed(Changed { key: None, parts });
        }
    }
}

#[cfg(test)]
#[path = "machine_tests.rs"]
mod tests;
