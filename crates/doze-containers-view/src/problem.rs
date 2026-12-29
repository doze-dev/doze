//! Every refusal: a stable code, the exit class a script branches on, one sentence, notes, and the fix (the command
//! or change that solves it). The codes and classes are the doze CLI's published ones (`DZ…`; exit 2 usage, 4 not
//! found, 7 the stack is not running, 9 needs a yes, 10 the machine's problem, 11 partial), so `dzc` and
//! `doze containers` answer alike.

use crate::invocation::{Invocation, Os};
use doze_containers_proto::{ErrorCode, Fault};

/// How a run ended, as a class with a stable number and word (the doze CLI's table: codes are added, never
/// renumbered).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// It failed, for a reason with no code of its own.
    Failed,
    /// The command line is wrong.
    Usage,
    /// Nothing by that name.
    NotFound,
    /// It needs a yes and there is no terminal to ask.
    NeedsConfirmation,
    /// It needs a doze stack running, and doze is not running it.
    DaemonDown,
    /// The machine's problem: a socket, a permission, the network.
    Machine,
    /// Done, but not all of it could be checked.
    Partial,
    /// Ctrl-C or SIGTERM.
    Interrupted,
}

impl Exit {
    /// The process exit code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Exit::Failed => 1,
            Exit::Usage => 2,
            Exit::NotFound => 4,
            Exit::DaemonDown => 7,
            Exit::NeedsConfirmation => 9,
            Exit::Machine => 10,
            Exit::Partial => 11,
            Exit::Interrupted => 130,
        }
    }

    /// The word a `doze/v2` error document carries in `error.code`.
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Exit::Failed => "failed",
            Exit::Usage => "usage",
            Exit::NotFound => "not_found",
            Exit::DaemonDown => "daemon_down",
            Exit::NeedsConfirmation => "needs_confirmation",
            Exit::Machine => "machine",
            Exit::Partial => "partial",
            Exit::Interrupted => "interrupted",
        }
    }
}

/// A problem's identity: its `DZ` code, the exit number and the class word. A program that carries the commands
/// beside its own (the doze CLI) can hand in a code of its own with [`Code::of`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Code {
    /// `DZ0409`.
    pub id: &'static str,
    /// The process exit code.
    pub exit: u8,
    /// The class word (`machine`).
    pub kind: &'static str,
}

impl Code {
    const fn new(id: &'static str, exit: Exit) -> Code {
        Code {
            id,
            exit: exit.code(),
            kind: exit.kind(),
        }
    }

    /// A code defined elsewhere, carried as it is.
    #[must_use]
    pub const fn of(id: &'static str, exit: u8, kind: &'static str) -> Code {
        Code { id, exit, kind }
    }

    /// Whether this is "done, but not all of it": drawn as a note (`!`), not as an error.
    #[must_use]
    pub fn partial(&self) -> bool {
        self.exit == Exit::Partial.code()
    }
}

/// The codes, as the doze CLI numbers them (the machine group 04, checks 05, running 07).
pub mod codes {
    use super::{Code, Exit};

    /// A command that is not built yet.
    pub const NOT_BUILT: Code = Code::new("DZ0001", Exit::Failed);
    /// A fault of ours.
    pub const BUG: Code = Code::new("DZ0002", Exit::Failed);
    /// A wrong command line.
    pub const USAGE: Code = Code::new("DZ0101", Exit::Usage);
    /// `-o json` with `-q`.
    pub const JSON_AND_QUIET: Code = Code::new("DZ0102", Exit::Usage);
    /// `install`: the engine is installed another way here.
    pub const ENGINE_PACKAGED: Code = Code::new("DZ0106", Exit::Usage);
    /// A file under the home (or Docker's configuration) cannot be written.
    pub const HOME_UNUSABLE: Code = Code::new("DZ0401", Exit::Machine);
    /// No engine answers on its socket.
    pub const ENGINE_DOWN: Code = Code::new("DZ0409", Exit::Machine);
    /// What answers speaks another control protocol.
    pub const ENGINE_PROTOCOL: Code = Code::new("DZ0410", Exit::Machine);
    /// The engine could not do it for a reason of the machine.
    pub const ENGINE_MACHINE: Code = Code::new("DZ0411", Exit::Machine);
    /// Another engine holds the default Docker socket.
    pub const SOCKET_HELD: Code = Code::new("DZ0412", Exit::Machine);
    /// A Docker context named `doze` that doze did not make.
    pub const CONTEXT_FOREIGN: Code = Code::new("DZ0413", Exit::Failed);
    /// `install`: no release carries an engine for this build or machine.
    pub const ENGINE_NO_BUILD: Code = Code::new("DZ0414", Exit::Machine);
    /// `install`: a download failed.
    pub const ENGINE_DOWNLOAD: Code = Code::new("DZ0415", Exit::Machine);
    /// `install`: the file is not the one the checksums name.
    pub const ENGINE_CHECKSUM: Code = Code::new("DZ0416", Exit::Failed);
    /// Some checks failed.
    pub const CHECKS_FAILED: Code = Code::new("DZ0501", Exit::Failed);
    /// Some checks could not be made.
    pub const NOT_ALL_CHECKED: Code = Code::new("DZ0503", Exit::Partial);
    /// It needs a yes and there is no terminal to ask.
    pub const NEEDS_YES: Code = Code::new("DZ0705", Exit::NeedsConfirmation);
    /// A doze stack's container asked to sleep or wake, and doze is not running the stack (the doze CLI's own
    /// `DZ0701`: it is the same refusal).
    pub const STACK_DOWN: Code = Code::new("DZ0701", Exit::DaemonDown);
    /// Interrupted.
    pub const INTERRUPTED: Code = Code::new("DZ0707", Exit::Interrupted);
    /// There was nothing to do, or the person said no.
    pub const NOTHING_TO_DO: Code = Code::new("DZ0709", Exit::Failed);
    /// The engine refused, with its reason.
    pub const ENGINE_REFUSED: Code = Code::new("DZ0712", Exit::Failed);
    /// The engine has nothing by that name.
    pub const ENGINE_NO_SUCH: Code = Code::new("DZ0713", Exit::NotFound);
    /// Containers are awake and the command would stop them.
    pub const CONTAINERS_RUNNING: Code = Code::new("DZ0714", Exit::NeedsConfirmation);
    /// A doze stack's daemon said it put its container to sleep or turned it off, and the engine still has it awake.
    pub const STACK_NOT_DONE: Code = Code::new("DZ0715", Exit::Failed);
    /// A log was shown to its end, and the engine says in it that output is missing.
    pub const OUTPUT_MISSING: Code = Code::new("DZ0717", Exit::Partial);
}

/// One problem, in the reader's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Its code and exit class.
    pub code: Code,
    /// One sentence.
    pub message: String,
    /// What else there is to know, a line each.
    pub notes: Vec<String>,
    /// The command or change that solves it (a second line continues the first).
    pub fix: Option<String>,
    /// An answer rather than an error (`nothing changed` after a "no"): said as it is, with no `error[…]` in
    /// front. The exit code is still the code's.
    pub plain: bool,
}

impl Problem {
    /// A problem with its sentence.
    #[must_use]
    pub fn new(code: Code, message: impl Into<String>) -> Problem {
        Problem {
            code,
            message: message.into(),
            notes: Vec::new(),
            fix: None,
            plain: false,
        }
    }

    /// With the fix.
    #[must_use]
    pub fn fix(mut self, fix: impl Into<String>) -> Problem {
        self.fix = Some(fix.into());
        self
    }

    /// With one more note.
    #[must_use]
    pub fn note(mut self, note: impl Into<String>) -> Problem {
        self.notes.push(note.into());
        self
    }

    /// It in one line, for a status or a log: the sentence, the notes and the fix.
    #[must_use]
    pub fn line(&self) -> String {
        let mut line = self.message.clone();
        for note in &self.notes {
            line = format!("{line}: {note}");
        }
        match &self.fix {
            Some(fix) => format!("{line}. To mend it: {fix}"),
            None => line,
        }
    }

    /// What is said after a "no": the words alone, exit 1.
    #[must_use]
    pub fn declined(words: &str) -> Problem {
        Problem {
            plain: true,
            ..Problem::new(codes::NOTHING_TO_DO, words)
        }
    }
}

/// The group a Linux install's socket belongs to.
pub const SOCKET_GROUP: &str = "doze-containers";

/// What was found where the engine's socket should be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Down {
    /// No socket there.
    Missing,
    /// A socket nothing takes the connection on; why, in the system's words.
    Dead(String),
    /// A socket this person may not open (Linux: the socket is the group's). `joined`: they are in the group by now, and
    /// this program was started from a login that is older than that.
    Denied { joined: bool },
}

impl Down {
    /// What a refused connection to `socket` found there, by what connecting said. `joined` is asked only when the socket
    /// may not be opened.
    #[must_use]
    pub fn found(
        socket: &std::path::Path,
        why: &std::io::Error,
        joined: impl FnOnce(&std::path::Path) -> bool,
    ) -> Down {
        if why.kind() == std::io::ErrorKind::PermissionDenied {
            Down::Denied {
                joined: joined(socket),
            }
        } else if socket.exists() {
            Down::Dead(why.to_string())
        } else {
            Down::Missing
        }
    }
}

/// How an engine that does not answer is started, as the fix line says it: its install, on either system. On Linux
/// the socket unit then starts it on the first connection; on a Mac the per-user launchd job does. `daemon` and
/// `home` are where the program was found and the Doze home, for a front door that shows them.
#[must_use]
pub fn start_engine(os: Os, daemon: Option<&str>, home: &str, inv: &Invocation) -> String {
    let _ = (daemon, home);
    let install = inv.cmd("install");
    match os {
        // The app installs it at its start; one who has `dzc` has it without the app.
        Os::Mac if *inv == Invocation::DOZE => format!("open the Doze app once, or: {install}"),
        _ => install,
    }
}

/// What is said on a Mac beside the fix: what starts the engine, and that this program has none when it was not found.
fn by_hand(p: Problem, os: Os, daemon_found: bool) -> Problem {
    if os != Os::Mac {
        return p;
    }
    let p = p.note("launchd starts the engine on a Mac once it is installed for this Doze home");
    carried(p, os, daemon_found)
}

/// That this program has no engine to install, where that is so.
fn carried(p: Problem, os: Os, daemon_found: bool) -> Problem {
    match os {
        Os::Mac if !daemon_found => p.note(
            "this program carries no engine: it comes with doze-containers (Homebrew: its keg) or Doze.app",
        ),
        _ => p,
    }
}

/// The first thing a person with a container in doze.hcl reads on a new machine.
pub const NOT_INSTALLED: &str = "containers need doze's engine, which isn't installed yet";

/// Nothing answers at `socket`: what was found there and the one fix (`start`, from [`start_engine`]).
#[must_use]
pub fn engine_down(socket: &str, found: &Down, os: Os, start: &str, daemon_found: bool) -> Problem {
    match found {
        Down::Denied { joined: true } => Problem::new(
            codes::ENGINE_DOWN,
            format!("the engine's socket is not open to this login: {socket}"),
        )
        .note(format!(
            "you are in the group {SOCKET_GROUP}, and this program was started before you were"
        ))
        .fix(format!(
            "log in again (or `newgrp {SOCKET_GROUP}`); a stack that was up before: doze down, then doze up"
        )),
        Down::Denied { joined: false } => Problem::new(
            codes::ENGINE_DOWN,
            format!("the engine's socket is not yours to open: {socket}"),
        )
        .note(format!(
            "it belongs to the group {SOCKET_GROUP}, and you are not in it yet"
        ))
        .fix(format!(
            "sudo usermod -aG {SOCKET_GROUP} $USER   then log in again"
        )),
        Down::Dead(why) => by_hand(
            Problem::new(
                codes::ENGINE_DOWN,
                format!("no containers engine answers at {socket}"),
            )
            .note(match os {
                Os::Linux => format!(
                    "the socket is there but nothing takes the connection ({why}): the engine's activation is not loaded"
                ),
                Os::Mac => format!(
                    "the socket is there but nothing takes the connection ({why}): the engine is not running"
                ),
            }),
            os,
            daemon_found,
        )
        .fix(start),
        // What starts it makes the socket: without one it was never installed for this Doze home.
        Down::Missing => carried(
            Problem::new(codes::ENGINE_DOWN, NOT_INSTALLED),
            os,
            daemon_found,
        )
        .fix(start),
    }
}

/// What answers on the socket is not this protocol: `message` is the client's sentence. The fix is the
/// install of this program's engine.
#[must_use]
pub fn other_protocol(message: impl Into<String>, inv: &Invocation) -> Problem {
    Problem::new(codes::ENGINE_PROTOCOL, message).fix(inv.cmd("install"))
}

/// The engine runs and does not answer: `said` by who asked it, with what ends that.
#[must_use]
pub fn engine_silent(said: String, fix: String) -> Problem {
    Problem::new(codes::ENGINE_DOWN, said).fix(fix)
}

/// The engine answered `op` with a payload of another kind.
#[must_use]
pub fn unexpected(op: &str) -> Problem {
    Problem::new(
        codes::ENGINE_PROTOCOL,
        format!("the engine answered {op} with something else"),
    )
}

/// An engine's refusal, in the CLI's classes: what was not found exits 4, the machine's problems 10, the rest 1.
#[must_use]
pub fn fault(f: &Fault) -> Problem {
    if let Some(p) = crate::shared_folders::refused(&f.message) {
        return p;
    }
    let code = match f.code {
        ErrorCode::NotFound => codes::ENGINE_NO_SUCH,
        ErrorCode::WakeFailed | ErrorCode::Host | ErrorCode::Registry | ErrorCode::Protocol => {
            codes::ENGINE_MACHINE
        }
        ErrorCode::Cancelled => codes::INTERRUPTED,
        _ => codes::ENGINE_REFUSED,
    };
    let p = Problem::new(code, f.message.clone());
    match &f.hint {
        Some(h) => p.fix(h.clone()),
        None => p,
    }
}

/// `-o json` with `-q`.
#[must_use]
pub fn json_and_quiet() -> Problem {
    Problem::new(
        codes::JSON_AND_QUIET,
        "-o json and -q ask for opposite things",
    )
    .fix("pick one: -o json for a program, -q for ids alone")
}

/// `-a` with a verb.
#[must_use]
pub fn all_with_a_verb(verb: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::USAGE,
        format!("-a goes with the list, not with `{verb}`"),
    )
    .fix(inv.cmd("-a"))
}

/// `top` where it cannot draw: it takes the whole terminal and reads keys, so both must be one. `status -w` is
/// the same engine, redrawn as it changes, for a pipe or a program.
#[must_use]
pub fn top_needs_terminal(inv: &Invocation) -> Problem {
    Problem::new(
        codes::USAGE,
        "the live view needs a terminal: it draws the whole screen and reads keys",
    )
    .fix(format!(
        "{}   (the engine, redrawn as it changes; -o json for a program)",
        inv.cmd("status -w")
    ))
}

/// `top` could not put the terminal into its mode, or draw in it.
#[must_use]
pub fn top_terminal_failed(why: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_MACHINE,
        format!("the live view could not use this terminal: {why}"),
    )
    .fix(format!(
        "{}   (the engine, redrawn as it changes)",
        inv.cmd("status -w")
    ))
}

/// On Windows the engine runs inside WSL.
#[must_use]
pub fn windows(inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_DOWN,
        "Doze Containers runs inside WSL on Windows, not here yet",
    )
    .fix(format!(
        "run {} inside your WSL distribution",
        inv.program()
    ))
}

#[cfg(test)]
#[path = "problem_tests.rs"]
mod tests;
