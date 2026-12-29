//! Doctor's checks: each a row with its mark, what was found, and the fix when there is one. The rows that start
//! nothing (the engine answers, its program, the socket's path, docker, the default socket, the context) and the
//! three real tests (a pull, a name lookup from inside a container, a published port).

use crate::Container;
use crate::docker::{ContextState, Docker, Holder, Pointed};
use crate::engine;
use crate::format::{tilde, took};
use crate::invocation::{Invocation, Os};
use crate::needs;
use crate::problem::{Problem, codes};
use crate::text::{Line, Mark};
use doze_containers_proto::control::{EngineView, VmPhase};

/// How a check came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// As it should be.
    Ok,
    /// Worth a look; not a failure.
    Warn,
    /// Wrong.
    Fail,
    /// Could not be looked at.
    NotChecked,
}

impl State {
    /// Its word in a document.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            State::Ok => "ok",
            State::Warn => "warn",
            State::Fail => "fail",
            State::NotChecked => "notChecked",
        }
    }

    /// Its mark.
    #[must_use]
    pub const fn mark(self) -> Mark {
        match self {
            State::Ok => Mark::TICK,
            State::Warn => Mark::BANG,
            State::Fail => Mark::CROSS,
            State::NotChecked => Mark::DOT,
        }
    }
}

/// One check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// What was looked at (`default socket`).
    pub name: String,
    /// How it came out.
    pub state: State,
    /// What was found.
    pub detail: String,
    /// What follows from it, on a second line.
    pub more: Option<String>,
    /// The command that fixes it.
    pub fix: Option<String>,
}

impl Check {
    /// A check with what was found.
    #[must_use]
    pub fn new(name: &str, state: State, detail: impl Into<String>) -> Check {
        Check {
            name: name.to_owned(),
            state,
            detail: detail.into(),
            more: None,
            fix: None,
        }
    }

    /// With a second line.
    #[must_use]
    pub fn more(mut self, more: impl Into<String>) -> Check {
        self.more = Some(more.into());
        self
    }

    /// With the command that fixes it.
    #[must_use]
    pub fn fix(mut self, fix: impl Into<String>) -> Check {
        self.fix = Some(fix.into());
        self
    }

    /// Whether it is not a failure.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.state != State::Fail
    }

    /// What was found and what follows, as one text (a document's `detail`).
    #[must_use]
    pub fn whole(&self) -> String {
        match &self.more {
            Some(m) => format!("{}: {m}", self.detail),
            None => self.detail.clone(),
        }
    }
}

/// The engine answers (never wakes it): where, its state, what runs. No engine is a warning: it is installed
/// separately. Any other failure takes the problem's own fix; on Linux, without one, the install (a Mac has no
/// install command yet).
#[must_use]
pub fn engine_row(
    answer: Result<&EngineView, &Problem>,
    socket: &str,
    home: Option<&str>,
    os: Os,
    inv: &Invocation,
) -> Check {
    match answer {
        Ok(v) => {
            let mut detail = format!(
                "answers at {} · {}",
                tilde(socket, home),
                engine::state_word(v.vm)
            );
            if v.running > 0 {
                detail.push_str(&format!(" · {} running", v.running));
            }
            if let Some(p) = &v.problem {
                // A VM that is up did start: what stands against it is a warning, said as the engine said it.
                return if v.vm == VmPhase::Awake {
                    Check::new("engine", State::Warn, detail).more(p.message.clone())
                } else {
                    Check::new("engine", State::Fail, detail)
                        .more(format!("its last start failed: {}", p.message))
                };
            }
            let state = if v.vm == VmPhase::Failed {
                State::Fail
            } else {
                State::Ok
            };
            Check::new("engine", state, detail)
        }
        Err(p) if p.code == codes::ENGINE_DOWN => {
            let c = Check::new("engine", State::Warn, p.message.clone());
            match &p.fix {
                Some(f) => c.more(f.clone()).fix(f.clone()),
                None => c,
            }
        }
        Err(p) => {
            let c = Check::new("engine", State::Fail, p.message.clone());
            match (&p.fix, os) {
                (Some(f), _) => c.fix(f.clone()),
                (None, Os::Linux) => c.fix(inv.cmd("install")),
                (None, Os::Mac) => c,
            }
        }
    }
}

/// What needs the person, a row for each: a warning, for the engine itself works.
#[must_use]
pub fn notices(v: &EngineView, containers: &[Container], inv: &Invocation) -> Vec<Check> {
    let row = |i: needs::Item| {
        let c = Check::new("notice", State::Warn, i.said());
        match i.way_on(inv) {
            Some(way) => c.more(way.plain()).fix(way.plain()),
            None => c,
        }
    };
    let standing = needs::beside_the_state(v, containers);
    standing.into_iter().map(row).collect()
}

/// The engine's program is not where packaging puts it: the host's checks were not made. On Linux the fix is the
/// install, which can fetch it; a Mac's installs what is beside this program, so the row says where that comes from.
#[must_use]
pub fn program_missing(os: Os, inv: &Invocation) -> Check {
    let c = Check::new(
        "program",
        State::Warn,
        "doze-containerd is not beside this program (Doze.app's Resources, or libexec/doze-containers)",
    );
    match os {
        Os::Linux => c.more("the host's checks were not made").fix(inv.cmd("install")),
        Os::Mac => c.more(
            "the host's checks were not made; the program comes in doze-containers' download (Homebrew, the tarball) \
             or in Doze.app",
        ),
    }
}

/// The engine's own doctor did not answer.
#[must_use]
pub fn host_unanswered(program: &str) -> Check {
    Check::new(
        "host",
        State::NotChecked,
        format!("{program} --doctor --json did not answer"),
    )
}

/// A row of the engine's own doctor (`doze-containerd --doctor --json`): `found` is its `yes`, `no` or `unknown`.
#[must_use]
pub fn host_row(name: &str, found: Option<&str>, required: bool, detail: &str) -> Check {
    let state = match (found, required) {
        (Some("yes"), _) => State::Ok,
        (Some("no"), true) => State::Fail,
        (Some("no" | "unknown"), false) => State::Warn,
        _ => State::NotChecked,
    };
    Check::new(name, state, detail)
}

/// The socket's path fits a Unix socket.
#[must_use]
pub fn socket_path(len: usize, max: usize) -> Check {
    if len <= max {
        Check::new(
            "socket path",
            State::Ok,
            format!("{len} characters (the limit is {max})"),
        )
    } else {
        Check::new(
            "socket path",
            State::Fail,
            format!("{len} characters, over the limit of {max}"),
        )
        .more("a shorter DOZE_HOME, or DOZE_CONTAINERS_RUN")
    }
}

/// The docker CLI on the PATH, and whether it points here.
#[must_use]
pub fn docker_row(d: &Docker) -> Check {
    let Some(cli) = &d.cli else {
        let hint = d.install_cli.clone().unwrap_or_default();
        return Check::new(
            "docker",
            State::Warn,
            "no docker on your PATH (Doze brings none)",
        )
        .more(hint.clone())
        .fix(hint);
    };
    let named = match &d.cli_version {
        Some(v) => format!("{cli} {v}"),
        None => cli.clone(),
    };
    Check::new(
        "docker",
        State::Ok,
        match d.pointed() {
            Pointed::Shell => format!("{named} → doze (this shell)"),
            Pointed::Context => format!("{named} → doze (the doze context)"),
            Pointed::DefaultSocket => format!("{named} → doze"),
            Pointed::No => format!("{named} · not pointed here yet"),
        },
    )
}

/// Who holds the machine's default socket: tools that ignore `DOCKER_HOST` talk to it.
#[must_use]
pub fn default_socket(d: &Docker, inv: &Invocation) -> Check {
    let s = &d.default_socket;
    let cmd = inv.cmd("default");
    match s.holder {
        Holder::Doze => Check::new("default socket", State::Ok, format!("{} → doze", s.path)),
        Holder::None => Check::new("default socket", State::Warn, format!("{} is free", s.path))
            .more(format!("IDEs and test libraries look there · {cmd}"))
            .fix(cmd),
        h => Check::new(
            "default socket",
            State::Warn,
            format!("{} belongs to {}", s.path, h.name()),
        )
        .more(format!(
            "tools that ignore DOCKER_HOST still talk to it · {cmd}"
        )),
    }
}

/// The `doze` Docker context, when there is something to say about it.
#[must_use]
pub fn context(d: &Docker, inv: &Invocation) -> Option<Check> {
    let cmd = inv.cmd("context");
    match d.context {
        ContextState::Absent => None,
        ContextState::Present => Some(Check::new(
            "context",
            State::Ok,
            "the Docker context \"doze\" points at this engine",
        )),
        ContextState::Stale => Some(
            Check::new(
                "context",
                State::Warn,
                "the Docker context \"doze\" points at another Doze home",
            )
            .more(format!("{cmd} points it here"))
            .fix(cmd),
        ),
        ContextState::Foreign => Some(Check::new(
            "context",
            State::Warn,
            "a Docker context named \"doze\" exists that doze did not make; doze leaves it alone",
        )),
    }
}

/// The real tests could not begin: the engine would not wake.
#[must_use]
pub fn wake_failed(why: &str) -> Check {
    Check::new("wake", State::Fail, why)
}

/// Real tests that were not made, and why: a list that ends early must not read as one that passed.
#[must_use]
pub fn not_tested(why: &str) -> Check {
    Check::new(
        "real tests",
        State::Warn,
        format!("the tests with a container were not made: {why}"),
    )
}

/// The pull: `busybox:1.37 from Docker Hub in 1.3 s`.
#[must_use]
pub fn pull(image: &str, outcome: Result<u64, &str>) -> Check {
    match outcome {
        Ok(ms) => Check::new(
            "pull",
            State::Ok,
            format!("{image} from Docker Hub in {}", took(ms)),
        ),
        Err(why) => Check::new("pull", State::Fail, format!("could not pull {image}")).more(why),
    }
}

/// The name lookup from inside a container: its exit code, or why it could not run.
#[must_use]
pub fn name_lookup(name: &str, outcome: Result<i32, &str>) -> Check {
    match outcome {
        Ok(0) => Check::new(
            "name lookup",
            State::Ok,
            format!("a container resolved {name}"),
        ),
        Ok(code) => Check::new(
            "name lookup",
            State::Fail,
            format!("a container could not resolve {name}"),
        )
        .more(format!(
            "nslookup exited {code}: the engine's network, or this machine's DNS"
        )),
        Err(why) => Check::new(
            "name lookup",
            State::Fail,
            format!("a container could not resolve {name}"),
        )
        .more(why),
    }
}

/// The published port: a container's server answered on this machine in `ms` (said as every figure is: `21 ms`,
/// never `0.0 s`), or why not.
#[must_use]
pub fn published_port(port: Option<u16>, outcome: Result<u64, &str>) -> Check {
    let at = port.map_or_else(|| "127.0.0.1".to_owned(), |p| format!("127.0.0.1:{p}"));
    match outcome {
        Ok(ms) => Check::new(
            "published port",
            State::Ok,
            format!("{at} reached a container in {}", took(ms)),
        ),
        Err(why) => Check::new(
            "published port",
            State::Fail,
            format!("{at} did not answer"),
        )
        .more(why),
    }
}

/// The checks as lines: the mark, the name, what was found; what follows on a dim second line under it.
#[must_use]
pub fn lines(checks: &[Check]) -> Vec<Line> {
    lines_in(checks, usize::MAX)
}

/// The same in a window `columns` wide: what does not fit goes on under where it began.
#[must_use]
pub fn lines_in(checks: &[Check], columns: usize) -> Vec<Line> {
    let width = checks
        .iter()
        .map(|c| c.name.chars().count() + 2)
        .max()
        .unwrap_or(0)
        .max(11);
    let mut out = Vec::new();
    // Where what was found begins: the mark, two spaces, the name's column.
    let under = width + 3;
    let room = columns.saturating_sub(under).max(20);
    let indent = " ".repeat(under);
    for c in checks {
        for (n, part) in Line::of(c.detail.clone())
            .wrap(room)
            .into_iter()
            .enumerate()
        {
            let start = if n == 0 {
                let name = format!("  {:<width$}", c.name);
                c.state.mark().line().text(name)
            } else {
                Line::of(indent.clone())
            };
            out.push(start.then(part));
        }
        if let Some(m) = &c.more {
            for part in Line::new().dim(m.clone()).wrap(room) {
                out.push(Line::of(indent.clone()).then(part));
            }
        }
    }
    out
}

/// How the whole came out: nothing to add when every check passed or only warned; with a failure, how many
/// passed and the exit code (`Partial: 6 of 8 checks passed. Exit 1`); with only checks that could not be made, a
/// note (exit 11).
#[must_use]
pub fn verdict(checks: &[Check]) -> (Option<Line>, Option<Problem>) {
    let n = |s: State| checks.iter().filter(|c| c.state == s).count();
    if n(State::Fail) > 0 {
        let p = Problem::new(
            codes::CHECKS_FAILED,
            "some checks need attention (marked ✗ above)",
        )
        .fix("each ✗ says what it needs");
        let line = Line::of(format!(
            "Partial: {} of {} checks passed. Exit {}",
            n(State::Ok),
            checks.len(),
            p.code.exit
        ));
        return (Some(line), Some(p));
    }
    let unchecked = n(State::NotChecked);
    if unchecked > 0 {
        return (
            None,
            Some(Problem::new(
                codes::NOT_ALL_CHECKED,
                format!(
                    "{} of {} checked; {unchecked} could not be (marked ·)",
                    checks.len() - unchecked,
                    checks.len()
                ),
            )),
        );
    }
    (None, None)
}

#[cfg(test)]
#[path = "doctor_tests.rs"]
mod tests;
