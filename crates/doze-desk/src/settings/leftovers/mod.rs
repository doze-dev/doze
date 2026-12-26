//! Left behind (Go `serve/leftovers.go`): what stacks leave when they go out of step with doze, and a person has to decide
//! about. Daemons of this home for stacks the Library does not list, state folders with no stack, and routes for domains no
//! stack declares. Each has a way to clear it; nothing here is cleared unasked.
//!
//! Only what is proven to be this home's is listed: another doze home's daemon (a test's, another person's program) is
//! somebody's work, and looks the same in `ps`. The engines and apps that a killed daemon left running are not listed
//! either: doze has a record of each with what proves it, and the stack's next start or `doze down` stops them.
//!
//! doze's own daemon for the containers that projects share is never offered, nor the folder with the record of them:
//! no stack lists it, and it is no stack's (`doze_projects::shared` knows it).
//! doze's certificate authority is never offered (owner, 2026-12-13: the `.doze` names are primary to doze).
//!
//! Looking only reads: `ps`, the home's folders, and doze-names' word on which routes are left behind (the one owner
//! of what doze still needs; nothing here decides it again) ([`gather`]). [`find`] is a pure function of what was
//! read, so the tests feed it made-up machines. Clearing ([`clear`]) goes through [`super::repair::Hands`] and looks
//! again first.

mod clear;
mod gather;
mod routes;

use std::path::{Path, PathBuf};

use serde::Serialize;

pub use clear::{Cleared, chosen, cleaned_up, clear, clear_these, plan as plan_clear};
pub use gather::{Asks, gather, gather_with, parse_ps};
pub use routes::{forget_routes, routable, route_script};

/// One thing left behind (Go `view.Leftover`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Leftover {
    /// `daemon`, `state`, `route`.
    pub kind: &'static str,
    /// What [`clear`] takes: `pid:123:<mark>`, `dir:/…`, `route:shop.test`. A process has its mark in it
    /// ([`doze_os::identity::mark`]), so an id from an older list never means another process with the number.
    pub id: String,
    pub what: String,
    pub detail: String,
    /// Stop, Remove, Delete…
    pub action: String,
    /// A deletion of data: asked one by one, never cleared by Clean up.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub danger: bool,
    /// Removing it asks for the administrator's password.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub admin: bool,
}

impl Leftover {
    /// The heading of its kind in the list (Go `KINDS`).
    pub fn heading(kind: &str) -> &str {
        match kind {
            "daemon" => "daemons",
            "state" => "data",
            "route" => "network routes",
            other => other,
        }
    }
}

/// One `doze __daemon` process, as `ps` lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    /// What tells it from the next process with its number; empty: the system does not say, and nothing is proven of it.
    pub mark: String,
    /// When it started: "Nov 6 20:00".
    pub since: String,
    /// The doze.hcl it serves, canonical; and whether it is still there.
    pub daemon: String,
    pub config_there: bool,
    /// It is proven to be this home's.
    pub ours: bool,
    /// It started a moment ago: its stack may not be recorded yet.
    pub fresh: bool,
    /// It is doze's own daemon for the containers that projects share, which has no doze.hcl: never left behind.
    pub shares: bool,
}

/// A folder under `<home>/projects`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StateDir {
    pub dir: PathBuf,
    /// It has a project record: a stack the Library lists, missing files and all.
    pub listed: bool,
    /// A daemon holds it.
    pub running: bool,
    /// The record of the containers projects share is in it, or belongs in it: never left behind.
    pub shares: bool,
    /// Its size on disk, in words; empty when nothing is in it, or nobody asks.
    pub size: String,
}

/// What a look at the machine read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Machine {
    pub home: PathBuf,
    /// The doze.hcl of every stack the Library lists, or this home has a record of, canonical.
    pub known: Vec<String>,
    /// The daemons that run on this machine, whoever's.
    pub procs: Vec<Proc>,
    pub dirs: Vec<StateDir>,
    /// Routes doze wrote that no project claims (doze-names' word).
    pub routes: Vec<String>,
    /// This app can ask for the administrator's password.
    pub admin: bool,
    /// The person's home folder, for `~`.
    pub user_home: Option<String>,
}

impl Machine {
    fn tilde(&self, p: &Path) -> String {
        let s = p.to_string_lossy();
        doze_display::tilde(&s, self.user_home.as_deref()).into_owned()
    }
}

/// What the machine holds that no stack does (Go `Service.Leftovers`).
pub fn find(m: &Machine) -> Vec<Leftover> {
    let mut out = Vec::new();
    let left = |p: &&Proc| {
        p.ours && !p.shares && !p.fresh && !p.mark.is_empty() && !m.known.contains(&p.daemon)
    };
    for p in m.procs.iter().filter(left) {
        out.push(Leftover {
            kind: "daemon",
            id: format!("pid:{}:{}", p.pid, p.mark),
            what: if p.config_there {
                "a stack's daemon, for a stack Home does not list"
            } else {
                "a stack's daemon, for a doze.hcl that is gone"
            }
            .into(),
            detail: format!(
                "pid {} · {} · since {}",
                p.pid,
                m.tilde(Path::new(&p.daemon)),
                p.since
            ),
            action: "Stop".into(),
            ..Leftover::default()
        });
    }
    // An empty one asks for no decision.
    let nobodys = |d: &&StateDir| !d.listed && !d.running && !d.shares && !d.size.is_empty();
    for d in m.dirs.iter().filter(nobodys) {
        out.push(Leftover {
            kind: "state",
            id: format!("dir:{}", d.dir.to_string_lossy()),
            what: "data of a stack doze no longer lists".into(),
            detail: format!("{} · {}", m.tilde(&d.dir), d.size),
            action: "Delete…".into(),
            danger: true,
            ..Leftover::default()
        });
    }
    machine_parts(m, &mut out);
    out
}

/// Routes: the machine's, so removing them takes the administrator's password, asked once for all of them.
fn machine_parts(m: &Machine, out: &mut Vec<Leftover>) {
    let action = if m.admin {
        "Remove (one password)"
    } else {
        "Remove"
    };
    for d in &m.routes {
        out.push(Leftover {
            kind: "route",
            id: format!("route:{d}"),
            what: format!("a route sending {d} to doze"),
            detail: format!("/etc/resolver/{d} · no project claims it"),
            action: action.into(),
            admin: true,
            ..Leftover::default()
        });
    }
}

/// Those of `found` that the look before found as well. What is starting or stopping is out of step for a moment only, so
/// nothing is said to be left behind by one look.
#[must_use]
pub fn found_twice(before: &[Leftover], found: &[Leftover]) -> Vec<Leftover> {
    let again = |l: &&Leftover| before.iter().any(|b| b.id == l.id);
    found.iter().filter(again).cloned().collect()
}

/// How many there are: those Clean up clears, and those asked one at a time (data folders).
pub fn counts(items: &[Leftover]) -> (usize, usize) {
    let data = items.iter().filter(|l| l.danger).count();
    (items.len() - data, data)
}

/// The list's line under its heading (Go `Leftovers`).
pub fn summary(items: &[Leftover]) -> String {
    match items.len() {
        0 => "nothing: all that doze runs and keeps here is in use".into(),
        1 => "1 thing stacks left behind, out of step with doze".into(),
        n => format!("{n} things stacks left behind, out of step with doze"),
    }
}

/// The kinds present, in the order they were found.
pub fn kinds(items: &[Leftover]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for l in items {
        if !out.contains(&l.kind) {
            out.push(l.kind);
        }
    }
    out
}

/// How many of a kind show before "and N more like these · show all".
pub const SHOWN: usize = 6;

/// A folder's size on disk, in words (Go `du`).
pub fn size_words(n: u64) -> String {
    const KB: u64 = 1 << 10;
    const MB: u64 = 1 << 20;
    const GB: u64 = 1 << 30;
    #[allow(clippy::cast_precision_loss)] // WHY: a size in words, one decimal
    match n {
        n if n >= GB => format!("{:.1} GB", n as f64 / GB as f64),
        n if n >= MB => format!("{} MB", n >> 20),
        n if n >= KB => format!("{} KB", n >> 10),
        n => format!("{n} bytes"),
    }
}

#[cfg(test)]
mod shared_tests;
#[cfg(test)]
mod table_tests;
#[cfg(test)]
mod tests;
