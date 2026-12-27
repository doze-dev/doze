//! Left behind (Go `serve/leftovers.go`): what stacks leave when they go out of step with doze, and a person has to decide
//! about. A daemon of this home whose project's folder is gone, the state folder of such a project, and routes for domains no
//! stack declares. Each has a way to clear it; nothing here is cleared unasked.
//!
//! The list starts from this home's state folders, and a process is on it only as the one that is proven to hold such a
//! folder's lock ([`doze_daemon::state_folder`]). Everything else that runs on the machine, another home's daemon, a test's,
//! another person's, is not looked at. The engines and apps that a killed daemon left running are not listed: doze has a
//! record of each with what proves it, and the stack's next start or `doze down` stops them, as long as its doze.hcl is
//! there; once it is not, nothing does. While one of them runs, its folder is not offered either.
//!
//! doze's own daemon for the containers that projects share is never offered, nor the folder with the record of them:
//! no stack lists it, and it is no stack's (`doze_projects::shared` knows it).
//! doze's certificate authority is never offered (owner, 2026-12-13: the `.doze` names are primary to doze).
//!
//! Looking only reads ([`gather`]). [`find`] is a pure function of what was read, so the tests feed it made-up machines.
//! Clearing ([`clear`]) goes through [`super::repair::Hands`] and looks again first; the deed itself looks once more, under
//! the lock that a daemon takes.

mod clear;
mod gather;
mod routes;

use std::path::{Path, PathBuf};

use doze_daemon::state_folder::Runs;
use serde::Serialize;

pub use clear::{Cleared, chosen, cleaned_up, clear, clear_these, plan as plan_clear};
pub use gather::{gather, gather_with};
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
    /// Stop…, Remove, Delete…
    pub action: String,
    /// What its button asks before it does anything: what will end. Empty for what the run sheet shows first.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub ask: String,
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

/// A folder under `<home>/projects`. Of one that is `listed` or `shares`, nothing else is looked at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StateDir {
    pub dir: PathBuf,
    /// It has a project record: a stack the Library lists, missing files and all.
    pub listed: bool,
    /// The record of the containers projects share is in it, or belongs in it: never left behind.
    pub shares: bool,
    /// The project folder its daemon serves, or last served; `None`: nothing says.
    pub project: Option<PathBuf>,
    /// That folder was deleted or moved: not one on another git branch, nor on a disk that is not there now.
    pub gone: bool,
    /// The name of the project's folder, as the state folder's own name has it; empty for one that has none.
    pub name: String,
    /// When something last ran there: "21d ago"; empty when nothing says.
    pub used: String,
    /// What a deletion that was cut short has left. A person said yes to it already.
    pub remnant: bool,
    pub runs: Runs,
    /// How long its daemon has been up: "up 3h".
    pub up: String,
    /// The services its daemon was started with, by name.
    pub services: Vec<String>,
    /// The processes its records name that are not proven gone.
    pub recorded: Vec<u32>,
    /// Its size on disk, in words; empty when nothing is in it, or something runs there.
    pub size: String,
}

/// What a look at the machine read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Machine {
    pub home: PathBuf,
    pub dirs: Vec<StateDir>,
    /// Routes doze wrote that no project claims (doze-names' word).
    pub routes: Vec<String>,
    /// This app can ask for the administrator's password.
    pub admin: bool,
    /// The person's home folder, for `~`.
    pub user_home: Option<String>,
}

impl StateDir {
    /// It is a stack's, or the shared containers'.
    fn is_somebodys(&self) -> bool {
        self.listed || self.shares
    }
}

impl Machine {
    fn tilde(&self, p: &Path) -> String {
        let s = p.to_string_lossy();
        doze_display::tilde(&s, self.user_home.as_deref()).into_owned()
    }
}

/// What the machine holds that no stack does (Go `Service.Leftovers`).
pub fn find(m: &Machine) -> Vec<Leftover> {
    let mut out: Vec<Leftover> = m.dirs.iter().filter_map(|d| m.daemon(d)).collect();
    out.extend(m.dirs.iter().filter_map(|d| m.data(d)));
    machine_parts(m, &mut out);
    out
}

impl Machine {
    /// The row of the daemon that runs in `d`, when it is left behind: proven, and its project deleted.
    fn daemon(&self, d: &StateDir) -> Option<Leftover> {
        let Runs::Daemon { pid, mark } = &d.runs else {
            return None;
        };
        let project = d
            .project
            .as_deref()
            .filter(|_| d.gone && !d.is_somebodys())?;
        let said = [format!("pid {pid}"), self.tilde(project), d.up.clone()];
        let said: Vec<String> = said.into_iter().filter(|s| !s.is_empty()).collect();
        let its = match d.services.as_slice() {
            [] => "every service it runs".to_owned(),
            names => format!("every service it runs ({})", names.join(", ")),
        };
        Some(Leftover {
            kind: "daemon",
            id: format!("pid:{pid}:{mark}"),
            what: "a stack's daemon, for a project folder that is gone or moved".into(),
            detail: said.join(" · "),
            action: "Stop…".into(),
            ask: format!(
                "This stops the daemon of {} and {its}. Data stays.",
                self.tilde(project)
            ),
            ..Leftover::default()
        })
    }

    /// The row of the data in `d`, when it is left behind: nothing runs there, and its project is deleted or not known. An
    /// empty one asks for no decision.
    fn data(&self, d: &StateDir) -> Option<Leftover> {
        let idle = d.runs == Runs::Nothing && d.recorded.is_empty();
        let nobodys = !d.is_somebodys() && (d.gone || d.remnant || d.project.is_none());
        let whose = match &d.project {
            _ if d.remnant => "the rest of a folder whose deletion was cut short".to_owned(),
            Some(p) => format!("of {}, which is gone or moved", self.tilde(p)),
            None => unplaced(d),
        };
        (idle && nobodys && !d.size.is_empty()).then(|| Leftover {
            kind: "state",
            id: format!("dir:{}", d.dir.to_string_lossy()),
            what: "data of a stack doze no longer lists".into(),
            detail: format!("{} · {whose} · {}", d.size, self.tilde(&d.dir)),
            action: "Delete…".into(),
            ask: format!("This deletes {} of data for good.", d.size),
            danger: true,
            ..Leftover::default()
        })
    }
}

/// Of whom the data in `d` is, as far as can be told, when nothing says where its project is.
fn unplaced(d: &StateDir) -> String {
    let mut said = match d.name.as_str() {
        "" => "from a project nothing names".to_owned(),
        name => format!("from a project called {name}"),
    };
    if !d.used.is_empty() {
        said = format!("{said}, last used {}", d.used);
    }
    format!("{said}; an older doze did not note where. If you still have the project, keep this")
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
#[cfg(unix)]
mod folder_tests;
#[cfg(test)]
mod shared_tests;
#[cfg(test)]
mod table_tests;
#[cfg(test)]
mod tests;
