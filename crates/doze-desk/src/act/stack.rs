//! A whole stack's actions (Go `serve.Stack`): up as last time, up everything, up a chosen set, down, restart. A
//! stopped stack has no daemon to ask, so the CLI does them, in the stack's folder: `doze --json -y up --last` and
//! the rest, its machine contract (one envelope on stdout; progress on stderr; the exit code). Restart asks first whether
//! the stack would start again, then is down and up as last time, one after the other: two separate actions would race. Removing a stack is [`super::remove`].
//!
//! The run blocks: the app calls it off the UI thread, and marks the stack busy meanwhile ([`Busy`]).

use std::path::{Path, PathBuf};
use std::process::Command;

use doze_control::DiffersView;
use serde::Deserialize;

use super::failure::{Advice, Failure, failure_of};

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
    /// Down, then up as last time, unless the stack would not start again.
    Restart,
    /// This one (an up or a restart), and what it changes of a shared container is changed for every stack that uses
    /// it: the person was asked, and agreed to what they were shown.
    ChangeShared(Box<StackAction>, Vec<DiffersView>),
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
        Some(match action {
            "up-last" => StackAction::UpLast,
            "up-all" => StackAction::UpAll,
            "up" => StackAction::Up(chosen.to_vec()),
            "down" => StackAction::Down,
            "restart" => StackAction::Restart,
            "remove" | "forget" => StackAction::Remove,
            _ => return None,
        })
    }

    /// It, with what the question before it showed.
    #[must_use]
    pub fn having_shown(self, shown: &[DiffersView]) -> StackAction {
        match self {
            StackAction::ChangeShared(a, _) => StackAction::ChangeShared(a, shown.to_vec()),
            a => a,
        }
    }

    /// Its name, as [`StackAction::parse`] takes it.
    pub fn name(&self) -> &'static str {
        match self {
            StackAction::UpLast => "up-last",
            StackAction::UpAll => "up-all",
            StackAction::Up(_) => "up",
            StackAction::Down => "down",
            StackAction::Restart => "restart",
            StackAction::Remove => "remove",
            StackAction::ChangeShared(a, _) => match **a {
                StackAction::UpAll => "change-shared up-all",
                StackAction::Up(_) => "change-shared up",
                StackAction::Restart => "change-shared restart",
                _ => "change-shared up-last",
            },
        }
    }

    /// The services asked for by name.
    pub fn chosen(&self) -> Vec<String> {
        match self {
            StackAction::Up(names) => names.clone(),
            StackAction::ChangeShared(a, _) => a.chosen(),
            _ => Vec::new(),
        }
    }

    /// What the stack is while it runs.
    pub fn busy(&self) -> Busy {
        match self {
            StackAction::UpLast | StackAction::UpAll | StackAction::Up(_) => Busy::Starting,
            StackAction::Down => Busy::Stopping,
            StackAction::Restart => Busy::Restarting,
            StackAction::Remove => Busy::Removing,
            StackAction::ChangeShared(a, _) => a.busy(),
        }
    }

    /// What is said as it starts: "bringing shop up as last time…".
    pub fn said(&self, stack: &str) -> String {
        match self {
            StackAction::UpLast => format!("bringing {stack} up as last time…"),
            StackAction::UpAll => format!("bringing all of {stack} up…"),
            StackAction::Up(names) => format!("bringing up {}…", names.join(", ")),
            StackAction::Down => format!("stopping {stack}…"),
            StackAction::Restart => format!("restarting {stack} on the new doze.hcl…"),
            StackAction::Remove => format!("removing {stack} from doze…"),
            StackAction::ChangeShared(a, _) => a.said(stack),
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
        let mut l = line(&["lint", "--to-start"]);
        match self {
            StackAction::Restart => Some(l),
            StackAction::ChangeShared(a, shown) if **a == StackAction::Restart => {
                l.extend(as_shown(shown));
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
            StackAction::Restart => vec![line(&["down"]), line(&["up", "--last"])],
            StackAction::Remove => Vec::new(),
            StackAction::ChangeShared(a, shown) => {
                let mut runs = a.runs();
                for l in runs.iter_mut().filter(|l| l.iter().any(|w| w == "up")) {
                    l.extend(as_shown(shown));
                }
                runs
            }
        }
    }
}

/// The change allowed, as far as it was shown: a project, a setting or a volume that came since is asked about again.
fn as_shown(shown: &[DiffersView]) -> [String; 2] {
    let shown = serde_json::to_string(shown).unwrap_or_else(|_| "[]".to_owned());
    [CHANGE_AS.to_owned(), shown]
}

/// The flag that [`as_shown`] writes: its value is what was shown.
pub(crate) const CHANGE_AS: &str = "--change-shared-as";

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
    /// The data its containers start without now, a sentence each.
    pub without: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Envelope {
    #[serde(default)]
    warnings: Vec<String>,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    error: Option<EnvelopeError>,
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
    /// Where in doze.hcl, when it is a mistake there.
    #[serde(default)]
    span: Option<Place>,
}

#[derive(Debug, Deserialize)]
struct Place {
    file: String,
    line: usize,
}

impl Cli {
    /// Runs `doze <args>` in `dir` and waits.
    pub fn run(&self, dir: &Path, args: &[String]) -> Ran {
        let mut cmd = Command::new(&self.program);
        let out = doze_os::shell_env::give(&mut cmd)
            .args(args)
            .current_dir(dir)
            .env("NO_COLOR", "1")
            .env("DOZE_HOME", &self.home)
            .env_remove("DOZE_APP_CHILD")
            .output();
        match out {
            Ok(o) => read_ran(
                o.status.success(),
                &String::from_utf8_lossy(&o.stdout),
                &String::from_utf8_lossy(&o.stderr),
            ),
            Err(e) => Ran {
                ok: false,
                printed: format!("could not run {}: {e}", self.program.display()),
                ..Ran::default()
            },
        }
    }

    /// Does `action` to the stack in `dir` named `stack`: its question, then each of its runs in turn, stopping at the
    /// first that fails. `without` gets the data that containers start without since: it is said once, by the run that
    /// made them again, whatever became of the rest.
    pub fn stack(
        &self,
        action: &StackAction,
        (stack, dir): (&str, &Path),
        without: &mut Vec<String>,
    ) -> Result<(), Failure> {
        let mut done = |args: &[String], tell: bool| {
            let ran = self.run(dir, args);
            if tell {
                without.extend(ran.without);
            }
            if ran.ok {
                return Ok(());
            }
            let f = failure_of(&action.failed(stack), dir, &ran.printed).beside(ran.advice);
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
    Ran {
        ok: exit_ok && env.ok,
        printed,
        without: (env.warnings.into_iter())
            .filter(|w| doze_config::unseen::is_said_in(w))
            .collect(),
        differs: error.differs,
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
            StackAction::parse(restart.name(), &[]).map(|a| a.having_shown(&r.differs)),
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
