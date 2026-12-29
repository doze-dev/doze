//! A whole stack's actions (Go `serve.Stack`): up as last time, up everything, up a chosen set, down, restart. A
//! stopped stack has no daemon to ask, so the CLI does them, in the stack's folder: `doze --json -y up --last` and
//! the rest, its machine contract (one envelope on stdout; progress on stderr; the exit code). Restart asks first whether
//! the stack would start again, then is down and up as last time, one after the other: two separate actions would race. Removing a stack is [`super::remove`].
//!
//! The run blocks: the app calls it off the UI thread, and marks the stack busy meanwhile ([`Busy`]).
#![allow(clippy::disallowed_methods, reason = "the app runs it with `aside`")]

use std::path::{Path, PathBuf};
use std::process::Command;

use doze_control::DiffersView;
use serde::Deserialize;

use super::failure::{Advice, Failure, failure_of};
use super::halt::{Ended, Halt};
use super::old_folder::OldFolder;
use crate::StackKey;
use crate::still_runs::StillRuns;

/// What to do to a stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StackAction {
    /// Up as last time (the switch).
    UpLast,
    /// Up everything declared.
    UpAll,
    /// Up these, with what they need (the start sheet).
    Up(Vec<String>),
    Down,
    /// Down without waiting for anything: what does not stop at once is killed, a daemon that hangs too.
    DownNow,
    /// Down, then up as last time, unless the stack would not start again.
    Restart,
    /// This one (an up or a restart), and what it changes of a shared container is changed for every stack that uses
    /// it: the person was asked, and agreed to what they were shown.
    ChangeShared(Box<StackAction>, Vec<DiffersView>),
    /// This one (an up or a restart), though it does what these sentences say to data that is there (it stays behind in
    /// another container, or another major version starts on it): the person was asked. Within a change of a shared container, not around it.
    LeaveData(Box<StackAction>, Vec<String>),
    /// This one, with the data that the project had where its folder was before (`true`), or without it: the person was asked.
    OldData(Box<StackAction>, bool),
    /// Stop it, and stop listing it; every file stays.
    Remove,
}

/// What a stack is busy doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Busy {
    Starting,
    Stopping,
    Restarting,
    Removing,
}

impl Busy {
    /// `starting`, as the row and the banner say it ("starting…").
    pub fn word(self) -> &'static str {
        match self {
            Busy::Starting => "starting",
            Busy::Stopping => "stopping",
            Busy::Restarting => "restarting",
            Busy::Removing => "removing",
        }
    }

    /// `starting…`: what a row's state word says while it is under way.
    pub fn doing(self) -> &'static str {
        match self {
            Busy::Starting => "starting…",
            Busy::Stopping => "stopping…",
            Busy::Restarting => "restarting…",
            Busy::Removing => "removing…",
        }
    }

    /// `Starting…`: what a button says while it is under way.
    pub fn label(self) -> &'static str {
        match self {
            Busy::Starting => "Starting…",
            Busy::Stopping => "Stopping…",
            Busy::Restarting => "Restarting…",
            Busy::Removing => "Removing…",
        }
    }

    /// The banner's second line.
    pub fn detail(self) -> &'static str {
        match self {
            Busy::Stopping => "Every service stops; data stays.",
            Busy::Removing => "Its services stop; its folder and data stay on disk.",
            Busy::Starting | Busy::Restarting => {
                "Services start in the order they need each other; this page follows as they come up."
            }
        }
    }

    /// Whether the switch shows on while it is busy (everything but stopping is heading up).
    pub fn heading_up(self) -> bool {
        matches!(self, Busy::Starting | Busy::Restarting)
    }
}

impl StackAction {
    /// The action Go's pages name (`up-last`, `up-all`, `up` with `chosen`, `down`, `restart`, `remove`/`forget`).
    pub fn parse(action: &str, chosen: &[String]) -> Option<StackAction> {
        if let Some(inner) = action.strip_prefix("change-shared ") {
            // With nothing shown it covers nothing ([`StackAction::having_shown`]).
            return StackAction::parse(inner, chosen)
                .map(|a| StackAction::ChangeShared(Box::new(a), Vec::new()));
        }
        if let Some(inner) = action.strip_prefix("leave-data ") {
            return StackAction::parse(inner, chosen)
                .map(|a| StackAction::LeaveData(Box::new(a), Vec::new()));
        }
        for (word, take) in [("take-data ", true), ("start-empty ", false)] {
            if let Some(inner) = action.strip_prefix(word) {
                return StackAction::parse(inner, chosen)
                    .map(|a| StackAction::OldData(Box::new(a), take));
            }
        }
        Some(match action {
            "up-last" => StackAction::UpLast,
            "up-all" => StackAction::UpAll,
            "up" => StackAction::Up(chosen.to_vec()),
            "down" => StackAction::Down,
            "down-now" => StackAction::DownNow,
            "restart" => StackAction::Restart,
            "remove" | "forget" => StackAction::Remove,
            _ => return None,
        })
    }

    /// It, with what the question before it showed: the shared containers it changes, and the data it leaves.
    #[must_use]
    pub fn having_shown(self, shown: &[DiffersView], left: &[String]) -> StackAction {
        match self {
            StackAction::ChangeShared(a, _) => {
                let a = Box::new(a.having_shown(&[], left));
                StackAction::ChangeShared(a, shown.to_vec())
            }
            StackAction::LeaveData(a, _) => StackAction::LeaveData(a, left.to_vec()),
            StackAction::OldData(a, take) => {
                StackAction::OldData(Box::new(a.having_shown(shown, left)), take)
            }
            a => a,
        }
    }

    /// It, with the data that `left` names left behind, and no other.
    #[must_use]
    pub fn leaving(self, left: &[String]) -> StackAction {
        match self {
            StackAction::ChangeShared(a, shown) => {
                StackAction::ChangeShared(Box::new(a.leaving(left)), shown)
            }
            StackAction::LeaveData(a, _) => StackAction::LeaveData(a, left.to_vec()),
            a => StackAction::LeaveData(Box::new(a), left.to_vec()),
        }
    }

    /// The changes of shared containers that were agreed to.
    pub(crate) fn changes(&self) -> &[DiffersView] {
        match self {
            StackAction::ChangeShared(_, shown) => shown,
            StackAction::OldData(a, _) => a.changes(),
            _ => &[],
        }
    }

    /// The data that was agreed to be left.
    pub(crate) fn leaves(&self) -> &[String] {
        match self {
            StackAction::ChangeShared(a, _) | StackAction::OldData(a, _) => a.leaves(),
            StackAction::LeaveData(_, left) => left,
            _ => &[],
        }
    }

    /// Its name, as [`StackAction::parse`] takes it.
    pub fn name(&self) -> String {
        let word = match self {
            StackAction::UpLast => "up-last",
            StackAction::UpAll => "up-all",
            StackAction::Up(_) => "up",
            StackAction::Down => "down",
            StackAction::DownNow => "down-now",
            StackAction::Restart => "restart",
            StackAction::Remove => "remove",
            StackAction::ChangeShared(a, _) => return format!("change-shared {}", a.name()),
            StackAction::LeaveData(a, _) => return format!("leave-data {}", a.name()),
            StackAction::OldData(a, true) => return format!("take-data {}", a.name()),
            StackAction::OldData(a, false) => return format!("start-empty {}", a.name()),
        };
        word.to_owned()
    }

    /// The services asked for by name.
    pub fn chosen(&self) -> Vec<String> {
        match self {
            StackAction::Up(names) => names.clone(),
            StackAction::ChangeShared(a, _)
            | StackAction::LeaveData(a, _)
            | StackAction::OldData(a, _) => a.chosen(),
            _ => Vec::new(),
        }
    }

    /// What the stack is while it runs.
    pub fn busy(&self) -> Busy {
        match self {
            StackAction::UpLast | StackAction::UpAll | StackAction::Up(_) => Busy::Starting,
            StackAction::Down | StackAction::DownNow => Busy::Stopping,
            StackAction::Restart => Busy::Restarting,
            StackAction::Remove => Busy::Removing,
            StackAction::ChangeShared(a, _)
            | StackAction::LeaveData(a, _)
            | StackAction::OldData(a, _) => a.busy(),
        }
    }

    /// What is said as it starts: "bringing shop up as last time…".
    pub fn said(&self, stack: &str) -> String {
        match self {
            StackAction::UpLast => format!("bringing {stack} up as last time…"),
            StackAction::UpAll => format!("bringing all of {stack} up…"),
            StackAction::Up(names) => format!("bringing up {}…", names.join(", ")),
            StackAction::Down => format!("stopping {stack}…"),
            StackAction::DownNow => format!("ending {stack} now…"),
            StackAction::Restart => format!("restarting {stack} on the new doze.hcl…"),
            StackAction::Remove => format!("removing {stack} from doze…"),
            StackAction::ChangeShared(a, _)
            | StackAction::LeaveData(a, _)
            | StackAction::OldData(a, _) => a.said(stack),
        }
    }

    /// The headline when it does not work: "Couldn't start shop".
    pub fn failed(&self, stack: &str) -> String {
        let verb = match self.busy() {
            Busy::Starting => "start",
            Busy::Stopping => "stop",
            Busy::Restarting => "restart",
            Busy::Removing => return format!("Removing {stack} failed"),
        };
        format!("Couldn't {verb} {stack}")
    }

    /// What is asked before anything is done, a command line after `doze`: whether a new daemon would start doze.hcl as it
    /// is now. A no leaves the stack as it is. Only Restart has something to lose: it stops a stack that runs.
    pub fn question(&self) -> Option<Vec<String>> {
        match self {
            StackAction::Restart => Some(line(&["lint", "--to-start"])),
            StackAction::ChangeShared(a, _)
            | StackAction::LeaveData(a, _)
            | StackAction::OldData(a, _) => {
                let mut l = a.question()?;
                // `doze lint` has no such flag: a stack that runs here is not asked it.
                if !matches!(self, StackAction::OldData(..)) {
                    l.extend(self.agreed());
                }
                Some(l)
            }
            _ => None,
        }
    }

    /// The CLI runs it takes, in order: each a command line after `doze`.
    pub fn runs(&self) -> Vec<Vec<String>> {
        match self {
            StackAction::UpLast => vec![line(&["up", "--last"])],
            StackAction::UpAll => vec![line(&["up", "--all"])],
            StackAction::Up(names) => {
                let mut l = line(&["up"]);
                l.extend(names.iter().cloned());
                vec![l]
            }
            StackAction::Down => vec![line(&["down"])],
            StackAction::DownNow => vec![line(&["down", "--now"])],
            StackAction::Restart => vec![line(&["down"]), line(&["up", "--last"])],
            StackAction::Remove => Vec::new(),
            StackAction::ChangeShared(a, _)
            | StackAction::LeaveData(a, _)
            | StackAction::OldData(a, _) => {
                let mut runs = a.runs();
                for l in runs.iter_mut().filter(|l| l.iter().any(|w| w == "up")) {
                    l.extend(self.agreed());
                }
                runs
            }
        }
    }

    /// What was agreed to by this one alone, as far as it was shown: a project, a setting, a volume or a block that came
    /// since is asked about again.
    fn agreed(&self) -> Vec<String> {
        let (flag, shown) = match self {
            StackAction::ChangeShared(_, shown) => (CHANGE_AS, serde_json::to_string(shown)),
            StackAction::LeaveData(_, left) => (LEAVE_AS, serde_json::to_string(left)),
            StackAction::OldData(_, true) => return vec!["--take-data".to_owned()],
            StackAction::OldData(_, false) => return vec!["--start-empty".to_owned()],
            _ => return Vec::new(),
        };
        vec![flag.to_owned(), shown.unwrap_or_else(|_| "[]".to_owned())]
    }
}

/// The flags for what was agreed to: the value of each is what was shown.
pub(crate) const CHANGE_AS: &str = "--change-shared-as";
pub(crate) const LEAVE_AS: &str = "--data-agreed-as";

/// The command line `a`, for a program to read: one envelope, no questions.
fn line(a: &[&str]) -> Vec<String> {
    ["--json", "-y"]
        .iter()
        .chain(a)
        .map(|s| (*s).to_owned())
        .collect()
}

/// The doze CLI, run for a stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cli {
    /// The `doze` to run.
    pub program: PathBuf,
    /// The doze home it works in: the one the app shows (a fixture's own, never the real one by accident).
    pub home: PathBuf,
}

/// What one CLI run ended with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ran {
    pub ok: bool,
    /// What it printed on stderr (its progress, its warnings), then its error, as a person would have read it.
    pub printed: String,
    /// What its error says beside the message.
    pub advice: Advice,
    /// The shared containers it was refused for.
    pub differs: Vec<DiffersView>,
    /// What it would do to data that is there, which it was refused for, a sentence each.
    pub leaves: Vec<String>,
    /// The data that the project had in another folder, which it was refused for.
    pub old_folder: Option<OldFolder>,
    /// The data its containers start without now, a sentence each.
    pub without: Vec<String>,
    /// It was ended on the way ([`Halt`]).
    pub halted: bool,
    /// Why a setting that was turned on does nothing here (`doze settings`).
    pub not_here: String,
}

#[derive(Debug, Default, Deserialize)]
struct Envelope {
    #[serde(default)]
    warnings: Vec<String>,
    /// Those that are of data; an older doze does not tell them apart.
    #[serde(default)]
    data_warnings: Vec<String>,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    error: Option<EnvelopeError>,
    #[serde(default)]
    data: serde_json::Value,
}

#[derive(Debug, Default, Deserialize)]
struct EnvelopeError {
    #[serde(default)]
    message: String,
    #[serde(default)]
    notes: Vec<String>,
    #[serde(default)]
    fix: String,
    #[serde(default)]
    differs: Vec<DiffersView>,
    #[serde(default)]
    data_asks: Vec<String>,
    #[serde(default)]
    old_folder: Option<OldFolder>,
    /// Where in doze.hcl, when it is a mistake there.
    #[serde(default)]
    span: Option<Place>,
}

#[derive(Debug, Deserialize)]
struct Place {
    file: String,
    line: usize,
}

/// The project was started with its folder `dir`, of which every file is read, and not with its doze.hcl.
fn reads_folder(key: &StackKey, dir: &Path) -> bool {
    let record = doze_projects::load(key.dir()).ok().flatten();
    record.is_some_and(|p| p.starts_with() == dir)
}

impl Cli {
    /// Runs `doze <args>` for the project in `dir` and waits.
    pub fn run(&self, dir: &Path, args: &[String]) -> Ran {
        self.run_until((dir, None), args, &Halt::default())
    }

    /// The same, for as long as `halt` lets it. A stop is told what it is of and runs in doze's home: a program that is to
    /// begin in a folder whose disk hangs never begins. A project of which the whole folder is read is always told so.
    fn run_until(
        &self,
        (dir, key): (&Path, Option<&StackKey>),
        args: &[String],
        halt: &Halt,
    ) -> Ran {
        crate::drawing::not_here("a command is run");
        let cmd = match args.iter().any(|a| a == "down") {
            true => self.command_for(args, (dir, key)),
            false => {
                let mut cmd = self.command(args, dir);
                if key.is_some_and(|k| reads_folder(k, dir)) {
                    cmd.arg("-c").arg(dir);
                }
                cmd
            }
        };
        match halt.run(cmd) {
            Ok(Ended::Itself { status, out, err }) => read_ran(
                status.success(),
                &String::from_utf8_lossy(&out),
                &String::from_utf8_lossy(&err),
            ),
            Ok(Ended::Halted) => Ran {
                halted: true,
                ..Ran::default()
            },
            Err(e) => Ran {
                ok: false,
                printed: format!("could not run {}: {e}", self.program.display()),
                ..Ran::default()
            },
        }
    }

    /// Does `action` to the stack `key` in `dir` named `stack`: its question, then each of its runs in turn, stopping at the
    /// first that fails. `without` gets the data that containers start without since: it is said once, by the run that
    /// made them again, whatever became of the rest.
    pub fn stack(
        &self,
        action: &StackAction,
        stack: (&str, &Path, &StackKey),
        without: &mut Vec<String>,
    ) -> Result<(), Failure> {
        self.stack_until(action, stack, without, &Halt::default())
    }

    /// Stops the stack `key` of the folder `dir` because the computer goes off: a `down` that says so, for the stack comes
    /// back after it. Whether it is known to be all down.
    pub(crate) fn down_for_shutdown(&self, (dir, key): (&Path, &StackKey)) -> bool {
        let args = line(&["down", "--for-shutdown"]);
        self.run_until((dir, Some(key)), &args, &Halt::default()).ok
    }

    fn command<A: AsRef<std::ffi::OsStr>>(&self, args: &[A], at: &Path) -> Command {
        crate::drawing::not_here("a command is made to be run");
        let mut cmd = doze_os::start::program(&self.program);
        doze_os::shell_env::give(&mut cmd)
            .args(args)
            .current_dir(at)
            .env("NO_COLOR", "1")
            .env("DOZE_HOME", &self.home)
            .env_remove("DOZE_APP_CHILD");
        cmd
    }

    /// The command about the stack of the folder `dir`, run from doze's home: that folder may be on a disk that is away.
    fn command_for<A: AsRef<std::ffi::OsStr>>(
        &self,
        args: &[A],
        (dir, key): (&Path, Option<&StackKey>),
    ) -> Command {
        let mut cmd = self.command(args, &self.home);
        cmd.arg("-c");
        match key.is_some_and(|k| reads_folder(k, dir)) {
            true => cmd.arg(dir),
            false => cmd.arg(dir.join("doze.hcl")),
        };
        cmd
    }

    /// What is known of each block of the stack `key` of the folder `dir` after a stop that did not end well. `doze down`
    /// says it too (`error.blocks`), but only as it ends: how it is later is `doze status`'s to say, so it always is.
    pub fn still_runs(&self, (dir, key): (&Path, &StackKey), halt: &Halt) -> StillRuns {
        let said = halt.output(self.command_for(&["--json", "status"], (dir, Some(key))));
        StillRuns::read(
            said.map(|s| String::from_utf8_lossy(&s).into_owned())
                .as_deref(),
        )
    }

    /// The same, for as long as `halt` lets it: what was ended has not failed, and what was to come after it is not begun.
    pub fn stack_until(
        &self,
        action: &StackAction,
        (stack, dir, key): (&str, &Path, &StackKey),
        without: &mut Vec<String>,
        halt: &Halt,
    ) -> Result<(), Failure> {
        let mut done = |args: &[String], tell: bool| {
            let ran = self.run_until((dir, Some(key)), args, halt);
            if tell {
                without.extend(ran.without);
            }
            if ran.ok || ran.halted {
                return Ok(());
            }
            let f = failure_of(&action.failed(stack), dir, &ran.printed).beside(ran.advice);
            if let Some(old) = ran.old_folder {
                return Err(f.moved(old, action));
            }
            if !ran.leaves.is_empty() {
                return Err(f.leaving(ran.leaves, action));
            }
            if ran.differs.is_empty() {
                return Err(f);
            }
            let differs = ran.differs.into_iter().map(Into::into).collect();
            Err(f.refused(differs, stack, action))
        };
        if let Some(args) = action.question() {
            done(&args, false).map_err(|f| Failure { kept: true, ..f })?;
        }
        action.runs().iter().try_for_each(|args| done(args, true))
    }
}

// fuzz:parser fuzz_envelope
/// One run's result from its exit, its stdout (the `--json` envelope) and its stderr. The envelope's `ok` must agree
/// with the exit; an older CLI with no envelope is read by its exit alone, its output as printed.
pub fn read_ran(exit_ok: bool, stdout: &str, stderr: &str) -> Ran {
    let env: Option<Envelope> = serde_json::from_str(stdout.trim()).ok();
    let mut printed = stderr.trim_end().to_owned();
    let message = env
        .as_ref()
        .and_then(|e| e.error.as_ref())
        .map(|e| e.message.trim().to_owned())
        .filter(|m| !m.is_empty());
    match (message, &env) {
        (Some(m), _) => {
            if !printed.contains(&m) {
                if !printed.is_empty() {
                    printed.push('\n');
                }
                printed.push_str("Error: ");
                printed.push_str(&m);
                if let Some(at) = env.as_ref().and_then(|e| e.error.as_ref()?.span.as_ref()) {
                    printed.push_str(&format!("\n  on {} line {}", at.file, at.line));
                }
            }
        }
        (None, None) if !stdout.trim().is_empty() => {
            if !printed.is_empty() {
                printed.push('\n');
            }
            printed.push_str(stdout.trim_end());
        }
        _ => {}
    }
    let env = env.unwrap_or(Envelope {
        ok: true,
        ..Envelope::default()
    });
    let error = env.error.unwrap_or_default();
    let mut without = env.data_warnings;
    for w in env.warnings {
        if doze_config::unseen::is_said_in(&w) && !without.contains(&w) {
            without.push(w);
        }
    }
    let not_here = env.data.get("not_here").and_then(|v| v.as_str());
    Ran {
        ok: exit_ok && env.ok,
        printed,
        without,
        not_here: not_here.unwrap_or_default().to_owned(),
        differs: error.differs,
        leaves: error.data_asks,
        old_folder: error.old_folder,
        halted: false,
        advice: Advice {
            notes: error.notes,
            fix: error.fix,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{Busy, StackAction, read_ran};

    #[test]
    fn each_action_runs_the_cli_as_go_did() {
        assert_eq!(
            StackAction::UpLast.runs(),
            vec![vec!["--json", "-y", "up", "--last"]]
        );
        let up = StackAction::parse("up", &["web".into(), "worker".into()]);
        assert_eq!(
            up.as_ref().map(StackAction::runs),
            Some(vec![
                vec!["--json", "-y", "up", "web", "worker"]
                    .into_iter()
                    .map(String::from)
                    .collect()
            ])
        );
        let r = StackAction::Restart.runs();
        assert_eq!(r.len(), 2, "down, then up as last time");
        assert_eq!(StackAction::Restart.busy(), Busy::Restarting);
        assert_eq!(StackAction::Down.said("shop"), "stopping shop…");
        assert_eq!(StackAction::UpAll.failed("shop"), "Couldn't start shop");
        assert!(StackAction::parse("nope", &[]).is_none());
        assert!(Busy::Starting.heading_up() && !Busy::Stopping.heading_up());
    }

    /// A refusal for a shared container's settings comes with who uses it and what differs, in the envelope.
    #[test]
    fn a_refusal_for_settings_is_read_whole() {
        let r = read_ran(
            false,
            r#"{"ok":false,"error":{"code":"differs","message":"market uses it","differs":[{"instance":"db","name":"postgres-18","projects":[{"name":"market","dir":"/m"}],"settings":["memory"]}]}}"#,
            "",
        );
        let names: Vec<&str> = r.differs.iter().map(|d| d.name.as_str()).collect();
        assert_eq!((r.ok, names), (false, vec!["postgres-18"]));
        let restart = StackAction::ChangeShared(Box::new(StackAction::Restart), r.differs.clone());
        assert_eq!(
            StackAction::parse(&restart.name(), &[]).map(|a| a.having_shown(&r.differs, &[])),
            Some(restart.clone())
        );
        let shown = r#"[{"instance":"db","name":"postgres-18","projects":[{"name":"market","dir":"/m"}],"settings":["memory"]}]"#;
        assert_eq!(
            restart.question().map(|q| q[2..].join(" ")),
            Some(format!("lint --to-start --change-shared-as {shown}"))
        );
        let last = restart.runs().pop();
        assert_eq!(
            last,
            Some(
                ["--json", "-y", "up", "--last", "--change-shared-as", shown]
                    .map(String::from)
                    .to_vec()
            )
        );
    }

    /// Of what `doze up` warns of, the data that is not used any more is told, whether the rest worked or not.
    #[test]
    fn what_a_container_starts_without_is_read_of_either_end() {
        let said = "container \"db\" starts without what is in volume \"data\", which stays and is not used";
        for ok in [true, false] {
            let env = serde_json::json!({"ok": ok, "warnings": ["no image yet", said]});
            assert_eq!(read_ran(ok, &env.to_string(), "").without, [said]);
            // By its kind, whatever its words.
            let moved = "this stack last ran from another folder";
            let env = serde_json::json!({"ok": ok, "warnings": ["no image yet", moved, said], "data_warnings": [moved, said]});
            assert_eq!(read_ran(ok, &env.to_string(), "").without, [moved, said]);
        }
    }

    #[test]
    fn a_run_is_read_from_its_envelope_and_its_exit() {
        let ok = read_ran(true, r#"{"schema":"doze/v1","ok":true}"#, "starting api…");
        assert!(ok.ok);
        let bad = read_ran(
            false,
            r#"{"schema":"doze/v1","ok":false,"error":{"code":"config_invalid","message":"doze.hcl:3,1-4: Unsupported block type","exit":5}}"#,
            "loading doze.hcl",
        );
        assert!(!bad.ok);
        assert_eq!(
            bad.printed,
            "loading doze.hcl\nError: doze.hcl:3,1-4: Unsupported block type"
        );
        let old = read_ran(false, "doze: no such flag --json\n", "");
        assert_eq!(old.printed, "doze: no such flag --json");
        let disagree = read_ran(true, r#"{"ok":false}"#, "");
        assert!(!disagree.ok, "an envelope that says it failed failed");
    }
}
