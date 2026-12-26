//! What doze needs from this machine, part by part, and the one privileged repair that puts it right (core plan P1,
//! section 5). Everything here is data: the checks a person reads (`doze doctor`, the app's Settings › Machine), the
//! repair's script, and what the repair says it will do are made from the same steps, so the three cannot drift.
//!
//! Nothing here asks for a password or runs a script: the caller runs the [`repair::Repair`]'s one plan its own way
//! (sudo in a terminal, the system's prompt from the app, a recorder in a test), through `doze_names::setup::run_plan`.
//!
//! - [`names`]: the `.doze` zone's machine setup (the network daemon, the resolver route), and who answers for it.
//! - [`https`]: https:// for the `.doze` names: the machine's authority made and trusted.
//! - [`domains`]: a stack's own domains: routed here, the authority trusted, stale routes.
//! - [`path`]: whether a terminal finds this doze.
//! - [`leftovers`]: what doze left behind that a person may want gone (routes nobody declares, names of dead processes).
//! - [`others`]: who else on this machine uses the names, for a program about to take the setup away.
//! - [`unasked`]: the repairs doctor makes with no password, through doze's repair helper.
//! - [`repair`]: the failing parts as one script under one prompt.

pub mod domains;
pub mod heal;
pub mod https;
pub mod leaving;
pub mod leftovers;
pub mod names;
pub mod others;
pub mod path;
pub mod repair;
mod repair_parts;
pub mod unasked;
pub use repair_parts::PATH_LINK;

use doze_names::setup::{Paths, Setup};
use serde::Serialize;

/// How one check came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ok,
    /// Works, with something worth knowing.
    Warn,
    Fail,
    /// Could not be looked at; never counted as passing.
    NotChecked,
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    /// What was checked: `names: network`, `domains: route dev.acme.com`, `registry`. The `names: ` and `domains: `
    /// prefixes are the machine contract the app's Settings › Machine reads (Go's doctor names them so).
    pub name: String,
    pub state: State,
    /// Whether it was verified to be fine (Go's `ok`, which the app reads): a check that could not be made is not `ok`,
    /// so the app never shows it as a tick; `state` says whether it failed or was not looked at.
    pub ok: bool,
    pub detail: String,
    /// The command that puts it right, when one does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    /// What a person may want to look at and need not read: fingerprints, dates, where a thing lives. The app shows
    /// these under Details, the CLI under the line; the line itself never carries them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<String>,
    /// The project folders a `domains: ` line is about: a route its stack's, the authority every stack's that serves
    /// from it; none for a line about no stack (a stale route). One verdict per stack is the lines that name it, which
    /// is all the app reads (one-owner machine row 3).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stacks: Vec<String>,
}

impl Check {
    pub fn new(name: impl Into<String>, state: State, detail: impl Into<String>) -> Check {
        Check {
            name: name.into(),
            state,
            ok: matches!(state, State::Ok | State::Warn),
            // Whatever a check quotes (a path, a system's error), no path in it shows a verbatim prefix.
            detail: shown_str(&detail.into()),
            fix: None,
            more: Vec::new(),
            stacks: Vec::new(),
        }
    }

    /// A check from a step that is either done or not.
    pub fn step(name: impl Into<String>, done: bool, detail: impl Into<String>) -> Check {
        Check::new(name, if done { State::Ok } else { State::Fail }, detail)
    }

    /// The command that tidies what a warning names (a check that works and wants a look): kept for a warning, as
    /// [`Check::fix`] keeps one for a failure.
    pub fn action(mut self, fix: &str) -> Check {
        if matches!(self.state, State::Warn | State::Fail) {
            self.fix = Some(fix.to_owned());
        }
        self
    }

    /// The details under the line.
    pub fn more(mut self, more: Vec<String>) -> Check {
        self.more = more.iter().map(|m| shown_str(m)).collect();
        self
    }

    /// The command that puts it right, kept only while it is failing.
    pub fn fix(mut self, fix: &str) -> Check {
        if self.state == State::Fail {
            self.fix = Some(fix.to_owned());
        }
        self
    }
}

/// The command that has this machine trust https:// for the `.doze` names (with the zone's setup, one password), typed
/// at doze's own command line. A check names the command of whichever program runs it ([`doze_names::setup::By`]).
pub const FIX_HTTPS: &str = "doze doctor --fix";
/// The command that sets a stack's domains up.
pub const FIX_DOMAINS: &str = "doze trust";
/// The command that replaces a broken authority.
pub const FIX_ROTATE: &str = "doze trust --rotate";

/// The machine being checked: its setup (system, files, the daemon setup installs) and whether the zone is on.
#[derive(Debug, Clone)]
pub struct Machine {
    pub setup: Setup,
    /// `DOZE_ZONE=off`: nothing about names is checked or set up.
    pub zone_off: bool,
    /// The other doze homes on this machine (the person's own `~/.doze` when this is a `DOZE_HOME`, and every home
    /// recorded there): the roots they stand for are never taken for leftovers. When the list of them could not be read,
    /// no root is.
    pub homes: Result<Vec<std::path::PathBuf>, Unread>,
}

/// The other doze homes whose roots are never leftovers: the person's own (`person`: `~/.doze` from the user database,
/// so a run under sudo with root's `HOME` still finds it) when `home` is another, and every home recorded there.
///
/// # Errors
/// The list of them is there and cannot be read.
pub fn other_homes(
    person: Option<std::path::PathBuf>,
    home: &std::path::Path,
) -> Result<Vec<std::path::PathBuf>, Unread> {
    let Some(person) = person else {
        return Ok(Vec::new());
    };
    let mut out = doze_names::known_homes::known(&person)?;
    out.insert(0, person);
    out.retain(|h| h != home);
    out.dedup();
    Ok(out)
}

impl Machine {
    /// The doze home whose names and domains are checked.
    pub fn home(&self) -> &std::path::Path {
        &self.setup.home
    }

    /// Every root a live home here stands for: this one's and [`Machine::homes`]'.
    ///
    /// # Errors
    /// A file that says which they are could not be read, so any root may be one.
    pub fn live_roots(&self) -> Result<Vec<String>, Unread> {
        let others = self.homes.as_ref().map_err(Clone::clone)?;
        let mut out = doze_names::ca::home_fingerprints(self.home())?;
        for h in others {
            out.extend(doze_names::ca::home_fingerprints(h)?);
        }
        Ok(out)
    }

    /// The system files: the real ones, or a test's.
    pub fn paths(&self) -> &Paths {
        &self.setup.paths
    }
}

pub use doze_names::unread::Unread;

/// Paths as a person reads them, never with Windows' verbatim `\\?\` (`doze_os::fs`'s, the one home).
pub use doze_os::fs::{shown, shown_text as shown_str};

/// Whether a `DOZE_ZONE` value switches the zone off: doze-names' one rule ([`doze_names::disabled_by`]).
pub use doze_names::disabled_by as zone_off;
