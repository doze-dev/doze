//! The commands of Doze Containers, as a library with two front doors: `dzc …` (doze-containers on its own) and
//! `doze containers …` (inside the doze CLI). One command tree, one set of words (`doze-containers-view`), one
//! `doze/v2` contract and one table of exit codes; the [`Invocation`] says which door was used, so every "fix:" and
//! "Next:" line names a command the person can type.
//!
//! Everything a run touches outside itself is passed in ([`Io`]): the two output streams and whether each is a
//! terminal, the environment, the Doze home the engine's socket is under, the clock, and the few things a command
//! may ask of the machine ([`Host`]: a privileged script, a download, another program's output). A test fills it
//! with buffers, a temporary home and a scripted engine; nothing here reads the process on its own.
//!
//! - [`run`]: one parsed command ([`args::Containers`]), for a program that parses it as part of its own command
//!   line (the doze CLI).
//! - [`main`]: a whole command line (`dzc status -w`), parsed here; [`command`] is its `clap` command.
//!
//! Reads (`the list`, `status`, `disk`, `doctor --quick`) never wake the engine. Without an engine every command
//! that needs one exits 10 naming the fix. On Windows the engine runs inside WSL (a later track): every command says
//! so.

pub mod args;
mod client;
#[cfg(unix)]
mod cmd;
#[cfg(unix)]
mod copies;
pub mod engine_data;
pub mod leaving;
mod out;
mod paint;
#[cfg(unix)]
mod place;
mod refused;
#[cfg(unix)]
mod render;
mod standalone;
mod system;
#[cfg(unix)]
mod table;
#[cfg(unix)]
pub mod terminal;

pub use client::{ClientInside, ClientRan, client_inside};
use doze_containers_view::Here;
pub use doze_containers_view::problem::codes::USAGE;
pub use doze_containers_view::{Invocation, Problem, problem::Code};
pub use out::error_document;
pub use refused::{Unrepeated, stdout, to_stderr};
pub use standalone::{asks_json, command, main};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
#[cfg(unix)]
pub use system::signals;
pub use system::{RELEASES, System, home, process};

/// What asks a program to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// Ctrl-C.
    Interrupt,
    /// `kill`, a supervisor, the end of a CI job.
    Terminate,
    /// The terminal was closed.
    HangUp,
}

impl Signal {
    /// All of them; when several came, the first here is told first.
    pub const ALL: [Signal; 3] = [Signal::HangUp, Signal::Terminate, Signal::Interrupt];

    /// Its number, the same on every Unix.
    #[must_use]
    pub const fn number(self) -> i32 {
        match self {
            Signal::HangUp => 1,
            Signal::Interrupt => 2,
            Signal::Terminate => 15,
        }
    }

    /// The exit code of a program that it ended, as a shell says it.
    #[must_use]
    pub const fn exit(self) -> u8 {
        match self {
            Signal::HangUp => 129,
            Signal::Interrupt => 130,
            Signal::Terminate => 143,
        }
    }

    /// As the engine takes it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Signal::HangUp => "SIGHUP",
            Signal::Interrupt => "SIGINT",
            Signal::Terminate => "SIGTERM",
        }
    }
}

/// [`Host::signals`] of a machine that is told of Ctrl-C alone.
pub fn ctrl_c_alone(pressed: Box<dyn Fn() -> bool>) -> Box<dyn Fn() -> Option<Signal>> {
    Box::new(move || pressed().then_some(Signal::Interrupt))
}

/// What a command may ask of the machine it runs on. The defaults do nothing and ask no one, so a test's host
/// answers only what it means to.
pub trait Host {
    /// An environment variable (unset and empty are the same to the commands).
    fn var(&self, name: &str) -> Option<String>;
    /// The person's own doze home, `~/.doze`, whatever `DOZE_HOME` says: it has the list of their others.
    fn person_home(&self) -> Option<PathBuf> {
        doze_names::known_homes::person_home()
    }
    /// The time now. A test's clock stands still.
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
    /// The person's zone now, in seconds east of UTC: the live view writes a log line's time in it. `None` when
    /// it is not known; the times are then said in UTC, marked `Z`.
    fn utc_offset(&self) -> Option<i32> {
        None
    }
    /// What to say before `block` of the stack `stack` (`doze_containers_view::shared::STACK`: the shared container of that
    /// name) is stopped, when that cuts its first start: no connection wakes it then. `None`: it does not, or nobody knows.
    fn cuts_first_start(&self, stack: &str, block: &str) -> Option<String> {
        let _ = (stack, block);
        None
    }
    /// This program's own path: where the engine's program is looked for beside it.
    fn exe(&self) -> Option<PathBuf> {
        None
    }
    /// A system file's path (`/var/run/docker.sock`, a systemd unit): the real one, or under a test's root.
    fn system_file(&self, path: &str) -> PathBuf {
        PathBuf::from(path)
    }
    /// How far a `.doze` name gets on this machine, for the Doze home `home`: names, or `localhost` ports. Files are
    /// read and nothing is asked, so nothing is woken.
    fn names_here(&self, home: &Path) -> Here {
        Here::read(home, &|p| self.system_file(p))
    }
    /// Runs `program` with `args` to its end and gives its exit code and standard output.
    fn output(&self, program: &Path, args: &[String]) -> io::Result<(i32, Vec<u8>)> {
        let _ = (program, args);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "nothing is run here",
        ))
    }
    /// Asks the person a yes-or-no question (it is already on stderr); `None` when there is no one to ask.
    fn ask(&self) -> Option<bool> {
        None
    }
    /// Reads one line the person types, without its newline; `None` when there is no one to ask.
    fn read_line(&self) -> Option<String> {
        None
    }
    /// Takes Ctrl-C over for a command that follows something until stopped (`status -w`, `logs -f`), so it ends
    /// cleanly: the answer says whether it was pressed since it was last asked. A second press that comes before the
    /// first was asked after ends the process.
    fn interrupt(&self) -> Box<dyn Fn() -> bool> {
        Box::new(|| false)
    }
    /// Takes over all that asks this program to end, for a command that has something to do first (a session's terminal to put
    /// right, a program to pass it on to): the answer says what came since it was last asked.
    fn signals(&self) -> Box<dyn Fn() -> Option<Signal>> {
        ctrl_c_alone(self.interrupt())
    }
    /// Whether the reader of standard output has gone (`| head` that has its lines): a follow ends then, though it has
    /// nothing to write.
    fn reader_gone(&self) -> bool {
        false
    }
    /// Standard input as bytes, for `run -i` and `exec -i`: `None` when it is not this host's to hand over.
    fn stdin(&self) -> Option<Box<dyn io::Read + Send>> {
        None
    }
    /// Puts the terminal in raw mode for `run -it` and `exec -it` (keys go to the container as typed, Ctrl-C
    /// among them); dropping what is given back restores it. `None` when there is no terminal to change.
    fn raw_terminal(&self) -> Option<Box<dyn Send>> {
        None
    }
    /// The terminal's size, columns then rows, for a container's own terminal: 0 and 0 when it was given none, `None` when
    /// there is no terminal (any more). It is asked often, so it starts no program.
    fn terminal_size(&self) -> Option<(u16, u16)> {
        None
    }
    /// Runs one script as root behind one prompt; `what` says what it is for. The refusal is the host's to word
    /// (a cancelled prompt, no way to ask, the script's own failure).
    fn privileged(&self, what: &str, script: &str) -> Result<(), Problem> {
        let _ = (what, script);
        Err(Problem::new(
            doze_containers_view::problem::codes::ENGINE_MACHINE,
            "no way to ask for an administrator's password here: run the command in a terminal",
        ))
    }
    /// Downloads `url` (at most `limit` bytes); the failure in words.
    fn fetch(&self, url: &str, limit: u64) -> Result<Vec<u8>, String> {
        let _ = (url, limit);
        Err("this program does not download".to_owned())
    }
    /// The machine this program sets `.doze` names up on, for the Doze home `home`: `dzc`'s, on a Mac. `None`: they are
    /// another program's to set up (doze has its own commands for it), and nothing is said of them here.
    #[cfg(target_os = "macos")]
    fn names_machine(&self, home: &Path) -> Option<doze_doctor::Machine> {
        let _ = home;
        None
    }
    /// Runs a names plan: its script as root behind one password asked `what` for, its other parts as the person.
    #[cfg(target_os = "macos")]
    fn names_plan(
        &self,
        plan: &doze_names::setup::Plan,
        what: &str,
    ) -> Result<(), doze_names::setup::Refused> {
        let _ = (plan, what);
        Err(doze_names::setup::Refused::Unsupported)
    }
    /// Asks doze's repair helper to do `verb`, with no password.
    #[cfg(target_os = "macos")]
    fn names_repair(&self, verb: doze_names::fixd::Verb) -> doze_names::fixd_client::Asked {
        let _ = verb;
        doze_names::fixd_client::Asked::NotInstalled
    }
    /// How long to wait for the network helper after its setup ran: launchd starts it a beat later.
    fn names_settle(&self) -> std::time::Duration {
        std::time::Duration::from_secs(6)
    }
    /// Fills in, for the containers of doze's stacks, what the doze that runs each says of it ([`Told`]). Nothing is asked
    /// when there is none among them. Another thread can own it: the live view asks while it keeps drawing. This program
    /// knows no doze.
    fn teller(&self) -> Teller {
        std::sync::Arc::new(|_| {})
    }

    /// The engine release this program is pinned to: the text of doze's `packaging/containers-engine.pin` (`engine
    /// X.Y.Z`, then that release's `SHA256SUMS` lines). `install` on Linux then fetches that version, checked against
    /// these sums. `None` (dzc, a test): the program's own version, checked against the release's `SHA256SUMS`.
    fn engine_pin(&self) -> Option<String> {
        None
    }
    /// Where the engine's release `version` is downloaded from (`install`): by default the engine's own release,
    /// `engine/v<version>` on doze-dev/doze-containers, whose file names `install` asks for.
    fn releases(&self, version: &str) -> String {
        format!("{}/engine/v{version}", system::RELEASES)
    }
    /// Asks the daemon of the doze stack `stack` to put its block `block` to sleep or wake it (`doze sleep mail` in
    /// the stack's folder): a container a doze stack owns is never slept behind its daemon's back. By default no stack
    /// is reached (`dzc` on its own), and the command says what to type instead.
    fn stack_verb(&self, stack: &str, block: &str, verb: StackVerb) -> Result<(), StackRefused> {
        let _ = (stack, block, verb);
        Err(StackRefused::Unreached)
    }

    /// [`Host::stack_verb`] as something another thread can own: the live view asks while it keeps drawing.
    fn stack_asker(&self) -> StackAsker {
        std::sync::Arc::new(|_, _, _| Err(StackRefused::Unreached))
    }

    /// The containers that projects share, as doze's daemon for them says; none where there are none, or where this
    /// program reaches no such daemon (`dzc` on its own).
    fn shared(&self) -> Result<Vec<SharedContainer>, Problem> {
        Ok(Vec::new())
    }

    /// What a reset of its container `name` would delete and leave, from that daemon.
    fn shared_reset(&self, name: &str) -> Result<doze_display::Reset, Problem> {
        Err(unreached(name, SharedAct::Reset))
    }

    /// Has that daemon do `act` to its container `name`: of its data, what a person `agreed` to lose by the names of
    /// [`Host::shared_reset`] is all that is deleted. What the daemon says of it, which may be nothing.
    fn shared_act(&self, name: &str, act: SharedAct, agreed: &Agreed) -> Result<String, Problem> {
        let _ = agreed;
        Err(unreached(name, act))
    }

    /// Whether the daemon of the doze stack `stack` follows the containers engine for its block `block` (it says the
    /// engine's phase of it): `false` for a daemon from an older doze, which keeps its own awake or asleep and so
    /// misses a container woken behind it. `true` when it cannot be told.
    fn stack_follows_engine(&self, stack: &str, block: &str) -> bool {
        let _ = (stack, block);
        true
    }
}

pub use doze_containers_view::address::here;
pub use doze_containers_view::elsewhere::elsewhere;
pub use doze_containers_view::shared::{
    Agreed, BRANCH, SharedAct, SharedContainer, Unwritten, put_down,
};
pub use doze_containers_view::verbs::stack_of;
pub use doze_containers_view::{Container, Told};

/// The daemon of the shared containers is not reached from here (`dzc` on its own).
#[must_use]
pub fn unreached(name: &str, act: SharedAct) -> Problem {
    doze_containers_view::shared::unreached(name, act, &Invocation::dzc())
}

pub use doze_containers_view::stack::StackVerb;

/// [`Host::teller`]'s answer.
pub type Teller = std::sync::Arc<dyn Fn(&mut [Container]) + Send + Sync>;

/// [`Host::stack_asker`]'s answer: a stack's name, its block and what is asked.
pub type StackAsker =
    std::sync::Arc<dyn Fn(&str, &str, StackVerb) -> Result<(), StackRefused> + Send + Sync>;

/// Why a stack's daemon did not do what [`Host::stack_verb`] asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StackRefused {
    /// This program reaches no doze stack.
    Unreached,
    /// Doze is not running that stack.
    Down,
    /// The daemon refused, in the host's words.
    Said(Problem),
}

/// Which standard streams are terminals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Terminals {
    /// Standard input.
    pub stdin: bool,
    /// Standard output.
    pub stdout: bool,
    /// Standard error.
    pub stderr: bool,
}

/// One run's surroundings.
pub struct Io<'a> {
    /// The machine.
    pub host: &'a dyn Host,
    /// Standard output: what the command produced.
    pub out: &'a mut dyn Write,
    /// Standard error: questions, notes and errors.
    pub err: &'a mut dyn Write,
    /// Which streams are terminals.
    pub term: Terminals,
    /// The Doze home (`~/.doze`): the engine's socket, data and log are under it on a Mac.
    pub home: PathBuf,
    /// This program's version, for the hello and for `install`.
    pub version: &'a str,
}

impl std::fmt::Debug for Io<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Io")
            .field("term", &self.term)
            .field("home", &self.home)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl Io<'_> {
    /// A variable that is set to something.
    #[must_use]
    pub fn var(&self, name: &str) -> Option<String> {
        self.host.var(name).filter(|v| !v.is_empty())
    }
}

/// The flags a front door has for every command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Globals {
    /// `-y`: answer yes (never to a typed word).
    pub yes: bool,
    /// `-q`: nothing on stdout; the exit code is the answer.
    pub quiet: bool,
    /// `--no-color`.
    pub no_color: bool,
}

/// Runs one parsed command and gives the process exit code. Everything is printed here: the result on stdout, in
/// the mode `-o` chose; questions, notes and errors on stderr.
pub fn run(c: &args::Containers, globals: &Globals, inv: &Invocation, io: &mut Io<'_>) -> u8 {
    let mode = out::Mode::new(c.output, globals, io);
    if mode.v2 && mode.quiet {
        return out::finish(
            io,
            &out::Mode { v2: false, ..mode },
            Err(doze_containers_view::problem::json_and_quiet()),
        );
    }
    let outcome = dispatch(c, &mode, inv, io);
    out::finish(io, &mode, outcome)
}

#[cfg(unix)]
fn dispatch(
    c: &args::Containers,
    mode: &out::Mode,
    inv: &Invocation,
    io: &mut Io<'_>,
) -> out::Outcome {
    cmd::dispatch(&mut cmd::Run { io, mode, inv }, c)
}

#[cfg(not(unix))]
fn dispatch(
    _c: &args::Containers,
    _mode: &out::Mode,
    inv: &Invocation,
    _io: &mut Io<'_>,
) -> out::Outcome {
    Err(doze_containers_view::problem::windows(inv))
}

/// The help of the whole command (board 17): what each word does, in one screen.
#[must_use]
pub fn help(inv: &Invocation) -> String {
    doze_containers_view::help::root(inv)
}

/// Docker's side of this machine, read without changing anything (the `docker` on the PATH and its version, the
/// `doze` context, who holds the default socket), and what `default` would do about that socket: what `status` and
/// `doctor` say of Docker, for a front door that draws it (the app's Engine page). It runs `docker --version`
/// through `host`; it never connects to the engine.
#[cfg(unix)]
#[must_use]
pub fn docker_side(
    host: &dyn Host,
    home: &Path,
) -> (
    doze_containers_view::docker::Docker,
    doze_containers_view::default::Decision,
) {
    let (mut out, mut err) = (io::sink(), io::sink());
    let mut io = Io {
        host,
        out: &mut out,
        err: &mut err,
        term: Terminals::default(),
        home: home.to_path_buf(),
        version: "",
    };
    let mode = out::Mode::new(None, &Globals::default(), &io);
    cmd::docker_side(&cmd::Run {
        io: &mut io,
        mode: &mode,
        inv: &Invocation::DOZE,
    })
}

/// Whether the engine of the doze home `home` answers, asked as a command of this library asks it: a connection starts its
/// daemon where the system holds its socket, and never a VM.
///
/// # Errors
/// Why not, and what mends it.
#[cfg(unix)]
pub fn engine_answers(host: &dyn Host, home: &Path, version: &str) -> Result<(), Problem> {
    let (mut out, mut err) = (io::sink(), io::sink());
    let mut io = Io {
        host,
        out: &mut out,
        err: &mut err,
        term: Terminals::default(),
        home: home.to_path_buf(),
        version,
    };
    let mode = out::Mode::new(None, &Globals::default(), &io);
    let x = cmd::Run {
        io: &mut io,
        mode: &mode,
        inv: &Invocation::DOZE,
    };
    place::Conn::open_as(&x, &place::of(x.io), "doctor").map(drop)
}

/// Where a change to where docker points is made (`DOCKER_CONFIG` or `~/.docker`'s config file and contexts, the
/// default socket), from the environment `var` reads: files and folders, for a watcher instead of a timer.
#[cfg(unix)]
#[must_use]
pub fn docker_spots(var: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    cmd::docker_spots(var)
}

/// Where a change to where docker points is made: nowhere doze points it on Windows, where `default` is not offered.
#[cfg(not(unix))]
#[must_use]
pub fn docker_spots(_var: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    Vec::new()
}

/// Whether `default` took the machine's default Docker socket for the engine under `home` (its record of what was
/// there is kept): what `default --undo` would give back. Reads one file.
#[cfg(unix)]
#[must_use]
pub fn default_taken(home: &Path) -> bool {
    cmd::default_taken(home)
}

/// The front doors that installed the engine under `home` (`dzc`, `doze`), the latest last; empty when neither did
/// (or on a system where the engine is not installed per home). Reads one file.
#[cfg(unix)]
#[must_use]
pub fn engine_doors(home: &Path) -> Vec<String> {
    cmd::engine_doors(home)
}
