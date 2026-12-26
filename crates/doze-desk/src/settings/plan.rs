//! The machine's privileged actions from the app, as data: what a job will do ([`Planned`], shown before any password
//! is asked for) and running it through [`Hands`]. Three jobs: Repair (the machine's setup: `doze dns-setup`,
//! `doze trust` in each stack that declares domains, the `PATH` link, stale routes), clearing what stacks left behind,
//! and `doze doctor` itself. Each step that needs root asks once, with the system's own prompt.

use std::path::{Path, PathBuf};

use super::cli::{Cli, Verb};
use super::leftovers::{self, Cleared};
use super::repair::{self, Fail, Hands, Outcome, Step};
use crate::view::StackView;

/// One thing a job will do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Planned {
    /// A doze command, as the person, in a folder (none: the doze home).
    Doze {
        what: String,
        dir: Option<PathBuf>,
        args: Vec<String>,
    },
    /// A script run as root, after the system's password prompt.
    Admin { what: String, script: String },
    /// A script run as the person, after root's, where macOS asks in its own dialog (its trust settings: as root under
    /// the app's prompt, macOS refuses them, "no user interaction was possible").
    AsYou { what: String, script: String },
    /// A process stopped by its exact pid.
    Stop { what: String, pid: u32 },
    /// A folder deleted.
    Delete { what: String, dir: PathBuf },
}

impl Planned {
    /// What it is for, in a few words.
    pub fn what(&self) -> &str {
        match self {
            Planned::Doze { what, .. }
            | Planned::Admin { what, .. }
            | Planned::AsYou { what, .. }
            | Planned::Stop { what, .. }
            | Planned::Delete { what, .. } => what,
        }
    }

    /// Whether it asks for the administrator's password: a script as root, or a doze command whose step is root's.
    pub fn asks(&self, cli: &Cli) -> bool {
        match self {
            Planned::Admin { script, .. } | Planned::AsYou { script, .. } => {
                !script.trim().is_empty()
            }
            Planned::Doze { args, .. } => cli.asks_root(args),
            Planned::Stop { .. } | Planned::Delete { .. } => false,
        }
    }

    /// The command as it will run, as a person would type it.
    pub fn command(&self, cli: &Cli) -> String {
        match self {
            Planned::Doze { args, .. } => cli.line(args),
            Planned::Admin { script, .. } | Planned::AsYou { script, .. } => script.clone(),
            Planned::Stop { pid, .. } => {
                format!("kill -TERM {pid}   (then -KILL if it is still there after 5 s)")
            }
            Planned::Delete { dir, .. } => {
                format!("rm -r {}", super::quote(&dir.to_string_lossy()))
            }
        }
    }
}

/// What a step asks of the person when it runs: the administrator's password (doze's prompt), only macOS's own dialog
/// (its trust settings, as the person), or nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asks {
    Nothing,
    Password,
    MacDialog,
}

impl Asks {
    /// For a step, from the script its command printed when asked (`--dry-run`), when it did: a script with no root
    /// block (`sudo sh`) and a block "as you" asks only in macOS's dialog, never for "one password"; one with nothing
    /// to do asks nothing. Unprinted, a command whose step is root's is taken to ask for the password.
    pub fn of(step: &Planned, cli: &Cli, printed: Option<&str>) -> Asks {
        match step {
            Planned::AsYou { script, .. } if !script.trim().is_empty() => return Asks::MacDialog,
            Planned::Doze { .. } if step.asks(cli) => {}
            _ if step.asks(cli) => return Asks::Password,
            _ => return Asks::Nothing,
        }
        let Some(text) = printed.filter(|t| !t.trim().is_empty()) else {
            return Asks::Password;
        };
        if text.contains("sudo sh <<") {
            Asks::Password
        } else if text.contains(super::cli::AS_YOU_MARK) {
            Asks::MacDialog
        } else if text.contains("nothing to do") {
            Asks::Nothing
        } else {
            Asks::Password
        }
    }

    /// The step's tag on the run sheet.
    pub fn words(self) -> &'static str {
        match self {
            Asks::Nothing => "no password",
            Asks::Password => "one password",
            Asks::MacDialog => "macOS will ask in its own dialog",
        }
    }
}

/// A privileged action the app runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// The machine's setup: what each failing part's fix does in a terminal.
    Repair(Vec<Step>),
    /// What stacks left behind, by the ids of the list that the person saw: what a later look finds as well is not taken.
    Clear(Vec<String>),
    /// `doze doctor`, its report as it prints it, in a stack's folder (doctor reads the names setting from one).
    Doctor(Option<PathBuf>),
}

impl Job {
    /// The sheet's title.
    pub fn title(&self) -> String {
        match self {
            Job::Repair(_) => "Fix everything on this Mac".into(),
            Job::Clear(ids) if ids.len() == 1 => "Clear a leftover".into(),
            Job::Clear(_) => "Clean up what stacks left behind".into(),
            Job::Doctor(_) => "Run doze doctor".into(),
        }
    }

    /// What a job with nothing to do says.
    pub fn nothing(&self) -> &'static str {
        match self {
            Job::Clear(_) => "nothing is left behind now",
            Job::Repair(_) | Job::Doctor(_) => "nothing to do: every part is in place",
        }
    }

    /// What it will do, step by step, doing nothing, and what it saw (the routes and leftovers it names): Run acts
    /// on those alone, never on something found later and not shown. `home` is the doze home, `admin` whether the
    /// app can ask for the password (leftovers needing it are refused without).
    pub fn plan(
        &self,
        cli: &Cli,
        home: &Path,
        stacks: &[StackView],
        admin: bool,
    ) -> (Vec<Planned>, Seen) {
        let mut seen = Seen::default();
        let planned = match self {
            Job::Repair(steps) => steps
                .iter()
                .map(|s| {
                    if s.prune {
                        let m = leftovers::gather(home, &[], true);
                        seen.routes.clone_from(&m.routes);
                        Planned::Admin {
                            what: s.what.clone(),
                            script: leftovers::route_script(&m.routes),
                        }
                    } else if !s.script.is_empty() {
                        Planned::Admin {
                            what: s.what.clone(),
                            script: s.script.clone(),
                        }
                    } else {
                        Planned::Doze {
                            what: s.what.clone(),
                            dir: s.dir.clone(),
                            args: s.args.clone(),
                        }
                    }
                })
                .collect(),
            Job::Clear(ids) => {
                let m = leftovers::gather(home, stacks, admin);
                seen.leftovers = leftovers::chosen(ids, &m);
                leftovers::plan_clear(&seen.leftovers, &m)
            }
            Job::Doctor(dir) => vec![Planned::Doze {
                what: "the machine's report".into(),
                dir: dir.clone(),
                args: cli.args(Verb::Doctor),
            }],
        };
        (planned, seen)
    }
}

/// What a plan named: Run acts on these alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    /// The stale routes a repair's prune step showed.
    pub routes: Vec<String>,
    /// The leftovers (by id) a clean-up showed.
    pub leftovers: Vec<String>,
}

/// How a job ended: what to say, whether it is bad news, and a repair's outcome (its words wait for doctor's next
/// look, [`Outcome::words`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub said: String,
    pub bad: bool,
    pub outcome: Option<Outcome>,
}

/// Runs a job through `hands`, acting only on what its plan showed (`seen`): `(home, stacks, admin)` as for the plan.
pub fn run(
    job: &Job,
    cli: &Cli,
    hands: &mut dyn Hands,
    (home, stacks, admin): (&Path, &[StackView], bool),
    seen: &Seen,
) -> Ended {
    match job {
        Job::Repair(steps) => {
            let mut prune = |h: &mut dyn Hands| prune_routes(home, &seen.routes, h);
            let out = repair::run(steps, hands, &mut prune);
            let (said, bad) = match &out {
                Outcome::Done => ("every step ran; doctor is looking again".into(), false),
                other => other.words(&[]),
            };
            Ended {
                said,
                bad,
                outcome: Some(out),
            }
        }
        Job::Clear(_) => {
            let m = leftovers::gather(home, stacks, admin);
            let Cleared { said, bad } = leftovers::clear_these(&seen.leftovers, &m, hands);
            Ended {
                said,
                bad,
                outcome: None,
            }
        }
        Job::Doctor(dir) => {
            let (said, bad) = match hands.doze(dir.as_deref(), &cli.args(Verb::Doctor)) {
                Ok(()) => ("doze doctor found everything in place".into(), false),
                Err(Fail::Cancelled) => ("doze doctor was cancelled".into(), true),
                Err(Fail::Failed(why) | Fail::Declined(why)) => {
                    (format!("doze doctor: {why}"), true)
                }
            };
            Ended {
                said,
                bad,
                outcome: None,
            }
        }
    }
}

/// Removes the stale routes the plan showed and that are stale still, behind one prompt, then forgets them (a
/// repair's step when no stack runs doze trust).
fn prune_routes(home: &Path, shown: &[String], hands: &mut dyn Hands) -> Result<(), Fail> {
    let m = leftovers::gather(home, &[], true);
    let routes: Vec<String> = m.routes.into_iter().filter(|r| shown.contains(r)).collect();
    let script = leftovers::route_script(&routes);
    if script.is_empty() {
        return Ok(());
    }
    hands.admin("remove stale routes", &script)?;
    leftovers::forget_routes(home, &routes).map_err(|e| Fail::Failed(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{Job, Planned};
    use crate::settings::cli::Cli;
    use crate::settings::repair::Step;

    fn step(what: &str, args: &[&str], script: &str) -> Step {
        Step {
            what: what.into(),
            dir: None,
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            script: script.into(),
            prune: false,
        }
    }

    #[test]
    fn a_repair_plans_its_commands_and_says_which_ask() {
        let cli = Cli::at("/x/doze".into());
        let job = Job::Repair(vec![
            step("the .doze names", &["dns-setup"], ""),
            step("put doze on your PATH", &[], "ln -sf a b"),
        ]);
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let (p, _) = job.plan(&cli, dir.path(), &[], true);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].command(&cli), "doze dns-setup");
        assert!(p[0].asks(&cli));
        assert_eq!(
            p[1],
            Planned::Admin {
                what: "put doze on your PATH".into(),
                script: "ln -sf a b".into()
            }
        );
        assert_eq!(job.title(), "Fix everything on this Mac");
        let (doctor, _) = Job::Doctor(None).plan(&cli, dir.path(), &[], true);
        assert_eq!(doctor[0].command(&cli), "doze doctor");
        assert!(!doctor[0].asks(&cli));
    }

    /// The names step whose only work is the person's trust says macOS asks in its own dialog, not "one password";
    /// with a root block it is one password, with nothing to do none.
    #[test]
    fn a_step_with_only_the_persons_trust_asks_in_macos_dialog() {
        use super::Asks;
        let cli = Cli::at("/x/doze".into());
        let names = Planned::Doze {
            what: "the .doze names".into(),
            dir: None,
            args: vec!["dns-setup".into()],
        };
        let as_you = format!(
            "# trust\n{}\nsh <<'DOZE_AS_YOU'\nset -e\nsecurity add-trusted-cert -d x\nDOZE_AS_YOU\n",
            doze_names::setup::AS_YOU_NOTE
        );
        assert_eq!(Asks::of(&names, &cli, Some(&as_you)), Asks::MacDialog);
        assert_eq!(Asks::MacDialog.words(), "macOS will ask in its own dialog");
        let both = format!("{as_you}sudo sh <<'DOZE_SETUP'\nx\nDOZE_SETUP\n");
        assert_eq!(Asks::of(&names, &cli, Some(&both)), Asks::Password);
        assert_eq!(
            Asks::of(&names, &cli, Some("✓ already set up — nothing to do")),
            Asks::Nothing
        );
        assert_eq!(Asks::of(&names, &cli, None), Asks::Password);
    }
}
