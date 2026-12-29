//! The Engine page's Docker card, "Run the checks" and "Engine log": the commands' own library
//! (`doze-containers-cli`), called as `doze containers …` is, so the app says what the CLI says. Each reads the
//! machine or waits on the engine: call them off the UI thread.
#![allow(clippy::disallowed_methods, reason = "the app runs it with `aside`")]

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

use doze_containers_cli::{Host, Invocation, Io, Terminals};
use doze_containers_view::default::Decision;
use doze_containers_view::docker::{Docker, Holder, Pointed};
use doze_containers_view::doctor;
use doze_containers_view::problem::{Problem, codes};
use doze_os::privilege::AdminError;

use crate::page::parts::Kv;

/// This machine, as the commands ask it: its environment, and a program run to its end (`docker --version`).
struct Here;

impl Host for Here {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn output(&self, program: &Path, args: &[String]) -> io::Result<(i32, Vec<u8>)> {
        let out = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        Ok((out.status.code().unwrap_or(-1), out.stdout))
    }

    /// The system's own administrator prompt (`doze_os::privilege`): the password goes into macOS's dialog, never
    /// into doze. Only "Make Doze the default Docker" and its undo ask for it here.
    fn privileged(&self, what: &str, script: &str) -> Result<(), Problem> {
        doze_os::privilege::admin(what, script).map_err(|e| {
            let why = match e {
                AdminError::Cancelled => {
                    "the administrator prompt was cancelled: nothing changed".to_owned()
                }
                other => other.to_string(),
            };
            Problem::new(codes::ENGINE_MACHINE, why)
        })
    }
}

/// The Docker card.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DockerCard {
    /// `docker`, `Default socket`, and the `doze` context when there is something to say of it.
    pub rows: Vec<Kv>,
    /// "Make Doze the default Docker…" is offered: only when the default socket would be taken (free, or a link
    /// left by a Docker that is gone), never when it would be refused.
    pub offer_default: bool,
    /// The line "Copy the shell line" copies: `eval "$(doze containers shell-init)"`.
    pub shell_line: String,
    /// "Give the default back…" is offered: the default socket is this engine's because `default` took it, and its
    /// record says what to put back (the sheet's promised undo).
    pub give_back: bool,
    /// How a `docker` typed in a terminal reaches this engine: what the sheet's first sentence may say.
    pub pointed: Option<Pointed>,
}

fn row(c: &doctor::Check, k: &str) -> Kv {
    Kv {
        k: k.to_owned(),
        v: c.detail.clone(),
        note: c.more.clone().unwrap_or_default(),
        ..Kv::default()
    }
}

/// The card, from what was found of Docker on this machine, what `default` would do about its socket, and whether
/// `default` took it (`taken`: its record is kept, so it can be given back).
#[must_use]
pub fn docker_card(d: &Docker, decision: Decision, taken: bool) -> DockerCard {
    let inv = Invocation::DOZE;
    let mut rows = vec![
        row(&doctor::docker_row(d), "docker"),
        row(&doctor::default_socket(d, &inv), "Default socket"),
    ];
    if let Some(c) = doctor::context(d, &inv) {
        rows.push(row(&c, "Context"));
    }
    DockerCard {
        rows,
        offer_default: matches!(decision, Decision::Take { .. }),
        shell_line: format!("eval \"$({})\"", inv.cmd("shell-init")),
        give_back: taken && d.default_socket.holder == Holder::Doze,
        pointed: Some(d.pointed()),
    }
}

/// The card for the engine under the doze home `home`, read from this machine (it runs `docker --version`).
#[must_use]
pub fn read_docker(home: &Path) -> DockerCard {
    let (d, decision) = doze_containers_cli::docker_side(&Here, home);
    docker_card(&d, decision, doze_containers_cli::default_taken(home))
}

/// This machine, as the status line asks it: its environment, and no program run (no `docker --version`).
struct Quiet;

impl Host for Quiet {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn output(&self, _: &Path, _: &[String]) -> io::Result<(i32, Vec<u8>)> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Where docker points for the engine under the doze home `home`: what the status line says. It runs no program;
/// it reads a few files and knocks once on the default socket.
#[must_use]
pub fn read_pointing(home: &Path) -> Docker {
    doze_containers_cli::docker_side(&Quiet, home).0
}

/// What a button on the Engine page runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    /// `doze containers doctor`: the checks, then the real tests (it wakes the engine: a person asked).
    Checks,
    /// `doze containers engine logs`: the engine's own log, read from its file (wakes nothing).
    EngineLog,
    /// `doze containers default`: the machine's default Docker socket pointed at this engine, behind the system's
    /// administrator prompt, refused as the command refuses ("Use Doze").
    MakeDefault,
    /// `doze containers default --undo`: what was there before is put back (the Docker card's undo).
    GiveBackDefault,
}

impl Tool {
    /// Its title over what it said.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Tool::Checks => "Checks",
            Tool::EngineLog => "Engine log",
            Tool::MakeDefault | Tool::GiveBackDefault => "Default Docker",
        }
    }

    /// The command it runs, after `doze containers`.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Tool::Checks => "doctor",
            Tool::EngineLog => "engine logs",
            Tool::MakeDefault => "default",
            Tool::GiveBackDefault => "default --undo",
        }
    }

    fn args(self) -> &'static [&'static str] {
        match self {
            Tool::Checks => &["doctor"],
            Tool::EngineLog => &["engine", "logs", "-n", "200"],
            Tool::MakeDefault => &["default"],
            Tool::GiveBackDefault => &["default", "--undo"],
        }
    }
}

/// What a tool said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    /// Which.
    pub tool: Tool,
    /// It exited 0.
    pub ok: bool,
    /// Its output and its errors, as a person reads them in a terminal (no colour).
    pub text: String,
}

/// Runs `tool` for the engine under `home`, as `doze containers` would, and gives what it printed.
#[must_use]
pub fn run(tool: Tool, home: &Path, version: &str) -> Said {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = {
        let mut io = Io {
            host: &Here,
            out: &mut out,
            err: &mut err,
            term: Terminals::default(),
            home: home.to_path_buf(),
            version,
        };
        let mut argv: Vec<OsString> = vec!["doze".into()];
        argv.extend(tool.args().iter().map(OsString::from));
        argv.extend(["-o", "plain"].map(OsString::from));
        doze_containers_cli::main(argv, &Invocation::DOZE, &mut io)
    };
    let mut text = String::from_utf8_lossy(&out).into_owned();
    text.push_str(&String::from_utf8_lossy(&err));
    Said {
        tool,
        ok: code == 0,
        text: text.trim_end().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use doze_containers_view::docker::{ContextState, DefaultSocket, Holder};

    fn docker(holder: Holder) -> Docker {
        Docker {
            host: "unix:///h/containers/run/docker.sock".into(),
            context: ContextState::Absent,
            default_socket: DefaultSocket {
                path: "/var/run/docker.sock".into(),
                holder,
                target: None,
                live: false,
            },
            cli: Some("/opt/homebrew/bin/docker".into()),
            cli_version: Some("29.1".into()),
            install_cli: None,
            env_host: None,
            current_context: None,
        }
    }

    /// The Docker card, in the words `doze containers doctor` uses.
    #[test]
    fn the_docker_card_says_what_doctor_says_and_offers_the_default_only_when_it_would_be_taken() {
        let card = docker_card(
            &docker(Holder::None),
            Decision::Take { leftover: None },
            false,
        );
        let said: Vec<(&str, &str, &str)> = card
            .rows
            .iter()
            .map(|r| (r.k.as_str(), r.v.as_str(), r.note.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                (
                    "docker",
                    "/opt/homebrew/bin/docker 29.1 · not pointed here yet",
                    ""
                ),
                (
                    "Default socket",
                    "/var/run/docker.sock is free",
                    "IDEs and test libraries look there · doze containers default"
                ),
            ]
        );
        assert!(card.offer_default);
        assert_eq!(card.shell_line, "eval \"$(doze containers shell-init)\"");
        let held = docker_card(
            &docker(Holder::DockerDesktop),
            Decision::Refuse(doze_containers_view::default::Refusal::Live),
            false,
        );
        assert!(
            !held.offer_default,
            "never offered when it would be refused"
        );
        let ours = docker_card(&docker(Holder::Doze), Decision::AlreadyOurs, true);
        assert!(!ours.offer_default);
        assert!(ours.give_back, "taken by `default`: its undo is offered");
        assert!(
            !docker_card(&docker(Holder::Doze), Decision::AlreadyOurs, false).give_back,
            "ours, but not by `default` (no record): nothing to give back"
        );
        assert!(!held.give_back);
        assert_eq!(card.pointed, Some(Pointed::No));
    }

    #[test]
    fn the_engine_log_of_a_home_with_no_engine_says_so_and_wakes_nothing() {
        let home = tempfile::tempdir().unwrap();
        let said = run(Tool::EngineLog, home.path(), "0.0.0");
        assert_eq!(said.tool.title(), "Engine log");
        assert!(!said.text.is_empty(), "it says something: {said:?}");
    }
}
