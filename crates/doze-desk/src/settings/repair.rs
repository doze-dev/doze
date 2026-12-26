//! Repair: the Machine table's one button (Go `serve/repair.go`). What each failing part's fix does in a terminal,
//! done from the app. The names and the domains are the CLI's own commands (`doze dns-setup`, `doze trust` in each
//! stack that declares domains), run as the person with `DOZE_ADMIN_PROMPT=1`, so their privileged step asks with the
//! system's administrator prompt instead of sudo and their logic stays in one place. Putting doze on the `PATH` is the
//! app's own script, through the same prompt (`doze_os::privilege::admin`). Each part that needs root asks once.
//!
//! The steps run through a [`Hands`], so a test (or a fixture) runs nothing on the machine.

use std::path::PathBuf;

use super::cli::{self, Verb};
use super::machine::{PATH_LINK, Part};

/// One step of a repair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// What is said: "the .doze names".
    pub what: String,
    /// A doze command, run in `dir` (none: the app's own folder).
    pub dir: Option<PathBuf>,
    pub args: Vec<String>,
    /// Or a script run as root.
    pub script: String,
    /// Or the stale routes removed by the app itself.
    pub prune: bool,
}

/// Why something the hands did failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// The person closed the administrator prompt.
    Cancelled,
    /// The person closed macOS's own dialog after part of the work ran (doze's prompt was answered, the root is in
    /// the keychain): cancelled, and the words say what stands, never "nothing was changed".
    Declined(String),
    /// It failed; the words say why.
    Failed(String),
}

/// What carries a repair or a clean-up out: the CLI, the administrator prompt, processes and files. The app's is the
/// real machine's; a test's records what it was asked.
pub trait Hands {
    /// Runs `doze <args>` in `dir` with the prompt in place of sudo.
    fn doze(&mut self, dir: Option<&std::path::Path>, args: &[String]) -> Result<(), Fail>;
    /// Runs `script` as root after the system's prompt; `what` finishes "doze needs an administrator's password to …".
    fn admin(&mut self, what: &str, script: &str) -> Result<(), Fail>;
    /// Runs `script` as the person, where macOS can show its own authorization dialog (the System trust settings,
    /// which it refuses to root under the app's prompt). Hands that cannot refuse.
    fn as_user(&mut self, what: &str, script: &str) -> Result<(), Fail> {
        let _ = script;
        Err(Fail::Failed(format!("{what}: these hands cannot run it")))
    }
    /// Asks process `pid` to stop.
    fn terminate(&mut self, pid: u32) -> Result<(), Fail>;
    /// Stops process `pid` at once.
    fn kill(&mut self, pid: u32) -> Result<(), Fail>;
    /// What tells process `pid` from the next one with its number; `None` once it is gone.
    fn mark(&mut self, pid: u32) -> Option<String>;
    /// Waits a little (a tenth of a second) for a process to go.
    fn pause(&mut self);
    /// Deletes a folder and everything in it.
    fn remove_dir(&mut self, dir: &std::path::Path) -> Result<(), Fail>;
}

/// What a repair came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing was missing.
    Nothing,
    /// Every step ran.
    Done,
    /// The prompt was closed; the steps before it stand.
    Cancelled,
    /// macOS's dialog was closed after part of a step ran: what stands.
    Declined(String),
    /// A step failed.
    Failed { what: String, why: String },
}

impl Outcome {
    /// What the app says, given the parts as doctor sees them afterwards; and whether it is bad news.
    pub fn words(&self, after: &[Part]) -> (String, bool) {
        match self {
            Outcome::Nothing => ("nothing to repair: this machine is set up".into(), false),
            Outcome::Cancelled => ("repair cancelled; nothing more was changed".into(), false),
            Outcome::Declined(what_stands) => (what_stands.clone(), true),
            Outcome::Failed { what, why } => (format!("setting up {what} failed: {why}"), true),
            Outcome::Done => {
                let still: Vec<&str> = after
                    .iter()
                    .filter(|p| (!p.ok || p.attention) && !p.fix.is_empty())
                    .map(|p| p.name.as_str())
                    .collect();
                if still.is_empty() {
                    ("this machine is set up".into(), false)
                } else {
                    (
                        format!(
                            "repaired what could be; still missing: {}",
                            still.join(", ")
                        ),
                        true,
                    )
                }
            }
        }
    }
}

fn doze_step(what: String, dir: Option<PathBuf>, args: &[&str]) -> Step {
    Step {
        what,
        dir,
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        script: String::new(),
        prune: false,
    }
}

/// The steps that put the failing parts in place (Go `repairSteps`). `link` is the app's own `doze`, put on the `PATH`
/// when doctor says a terminal does not find it.
pub fn steps(parts: &[Part], link: Option<&std::path::Path>) -> Vec<Step> {
    steps_with(parts, link, crate::library::zone_off())
}

/// [`steps`], told whether the `.doze` names are switched off.
///
/// One password heals everything: with the names on, every part is one `doze dns-setup`, told to set up the domains
/// of every stack doctor reports on (`--all-stacks`) and, when doctor says a terminal does not find the app's doze, the
/// program to link (`--link-path`). With the names off there is no zone to set up: each stack doctor named is its own
/// `doze trust`, and the link the app's own script.
pub fn steps_with(parts: &[Part], link: Option<&std::path::Path>, zone_off: bool) -> Vec<Step> {
    let wants = |p: &&Part| (!p.ok || p.attention) && !p.fix.is_empty();
    let need = |s: &str| parts.iter().filter(wants).any(|p| p.section == s);
    let mut declaring: Vec<&str> = Vec::new();
    for d in parts
        .iter()
        .filter(wants)
        .filter(|p| p.section == "domains")
        .flat_map(|p| p.stacks.iter())
    {
        if !declaring.contains(&d.as_str()) {
            declaring.push(d);
        }
    }
    let link = link.filter(|_| need("app"));
    let domains = !declaring.is_empty();
    let mut out = Vec::new();
    if !zone_off && (need("names") || domains || link.is_some()) {
        let mut args: Vec<String> = cli::words(Verb::Names)
            .iter()
            .map(|w| (*w).to_owned())
            .collect();
        if domains {
            args.push("--all-stacks".to_owned());
        }
        if let Some(l) = link {
            args.extend(["--link-path".to_owned(), l.to_string_lossy().into_owned()]);
        }
        out.push(Step {
            what: EVERYTHING.into(),
            dir: None,
            args,
            script: String::new(),
            prune: false,
        });
    } else {
        for dir in &declaring {
            let name = std::path::Path::new(dir)
                .file_name()
                .map_or_else(|| (*dir).to_owned(), |n| n.to_string_lossy().into_owned());
            out.push(doze_step(
                format!("{name}'s domains"),
                Some(PathBuf::from(dir)),
                cli::words(Verb::Trust),
            ));
        }
        if let Some(l) = link {
            out.push(link_step(l));
        }
    }
    // doze trust prunes stale routes in the same prompt; with no stack to run it in, the app prunes them itself.
    if need("domains")
        && declaring.is_empty()
        && parts
            .iter()
            .any(|p| !p.ok && p.name.starts_with(doze_names::setup::trust::STALE_ROUTE))
    {
        out.push(Step {
            what: "remove stale routes".into(),
            dir: None,
            args: Vec::new(),
            script: String::new(),
            prune: true,
        });
    }
    out
}

/// What the one step that heals everything is called on the plan sheet.
pub const EVERYTHING: &str = "everything doze sets up on this Mac, under one password";

fn link_step(link: &std::path::Path) -> Step {
    Step {
        what: "put doze on your PATH".into(),
        dir: None,
        args: Vec::new(),
        script: format!(
            "mkdir -p /usr/local/bin\nln -sf {} {PATH_LINK}",
            super::quote(&link.to_string_lossy())
        ),
        prune: false,
    }
}

/// Runs the steps in order, stopping at the first that fails or is cancelled (Go `repair`). `prune` removes the stale
/// routes, for the step that asks it.
pub fn run(
    steps: &[Step],
    hands: &mut dyn Hands,
    prune: &mut dyn FnMut(&mut dyn Hands) -> Result<(), Fail>,
) -> Outcome {
    if steps.is_empty() {
        return Outcome::Nothing;
    }
    for st in steps {
        let done = if st.prune {
            prune(hands)
        } else if !st.script.is_empty() {
            hands.admin(&st.what, &st.script)
        } else {
            hands.doze(st.dir.as_deref(), &st.args)
        };
        match done {
            Ok(()) => {}
            Err(Fail::Cancelled) => return Outcome::Cancelled,
            Err(Fail::Declined(what_stands)) => return Outcome::Declined(what_stands),
            Err(Fail::Failed(why)) => {
                return Outcome::Failed {
                    what: st.what.clone(),
                    why,
                };
            }
        }
    }
    Outcome::Done
}

/// What a doze command the app ran came to, from its output (Go `runStep`): cancelled when it says the prompt was;
/// else its last line says why.
pub fn doze_outcome(ok: bool, output: &str) -> Result<(), Fail> {
    if ok {
        return Ok(());
    }
    if output.contains(CANCELLED_TEXT) {
        return Err(Fail::Cancelled);
    }
    // macOS's dialog, after doze's prompt was answered: its words from the marker on say what stands.
    if let Some(line) = output
        .lines()
        .find_map(|l| l.find(MAC_DIALOG_CANCELLED_TEXT).and_then(|at| l.get(at..)))
    {
        return Err(Fail::Declined(line.trim().to_owned()));
    }
    Err(Fail::Failed(failure_line(output)))
}

/// Why a doze command failed, from what it printed: its error line (`error[DZ0406]: setup ran, but …`, without the
/// marker), which it prints beside the checks it made afterwards; else the last line that is not a passing check.
/// Never a ✓ line: quoting one as the failure says the opposite of what happened.
pub fn failure_line(output: &str) -> String {
    let lines: Vec<&str> = output
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let error = lines.iter().rev().find_map(|l| {
        let rest = l.get(l.find("error[")? + "error[".len()..)?;
        let (id, why) = rest.split_once("]:")?;
        Some(format!("{} ({id})", why.trim()))
    });
    error.unwrap_or_else(|| {
        lines
            .iter()
            .rev()
            .find(|l| !l.starts_with('✓'))
            .map_or_else(|| "it failed and said nothing".into(), |l| (*l).to_owned())
    })
}

/// What a cancelled prompt says, in the output of a doze command the app ran (Go `adminprompt.CancelledText`).
pub const CANCELLED_TEXT: &str = "the administrator prompt was cancelled";

/// What a doze command says when macOS's own dialog (the certificate authority's trust) was cancelled (doze-names
/// `MAC_DIALOG_CANCELLED`, which a test holds this to).
pub const MAC_DIALOG_CANCELLED_TEXT: &str = "cancelled in macOS's dialog";

/// The environment variable that has a doze command ask with the system's prompt (Go `adminprompt.Env`).
pub const PROMPT_ENV: &str = "DOZE_ADMIN_PROMPT";
