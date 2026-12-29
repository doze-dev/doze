//! Everything a run touches outside itself, passed in: the environment, the two output streams and whether each is a
//! terminal, the doze home, the registry, the clock, and the two things it may start (a browser, a background check).
//! `main` fills it from the process; the tests fill it with buffers, a temporary home and a registry on disk.

use crate::registry;
use doze_os::interrupt::Interrupt;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The process's own environment, as [`Host::env_lookup`] reads it.
pub fn process_env() -> doze_hcl::funcs::EnvLookup {
    std::sync::Arc::new(|name: &str| {
        if name.is_empty() || name.contains(['=', '\0']) {
            return None;
        }
        std::env::var(name).ok()
    })
}

/// What a run may ask of the machine it runs on.
pub trait Host {
    /// An environment variable (unset and empty are the same).
    fn var(&self, name: &str) -> Option<String>;
    /// The environment as doze.hcl's `env()` reads it, the same one [`Host::var`] reads: the process's own
    /// ([`process_env`]), or a test's. No default, so a host whose `var` hides the process's environment cannot leave
    /// this one reading it (a test's CLI once read the person's real `DOZE_HOME` that way).
    fn env_lookup(&self) -> doze_hcl::funcs::EnvLookup;
    /// Opens a web page in the person's browser.
    fn open_url(&self, url: &str) -> io::Result<()>;
    /// Starts `doze <args>` detached, never waited for (the background refresh).
    fn spawn_background(&self, args: &[&str]) -> io::Result<()>;
    /// This program's own path, which says how doze was installed.
    fn exe(&self) -> Option<PathBuf>;
    /// This doze's version, as `doze update` and its daily line judge it: [`VERSION`]. A test's host names a release,
    /// so the update paths a development build never takes are tested too.
    fn version(&self) -> &str {
        VERSION
    }
    /// The program `up` starts as the stack's daemon (`doze __daemon`): this one. A test's host names the built `doze`, or
    /// none, so nothing is started.
    fn daemon_exe(&self) -> Option<PathBuf> {
        self.exe()
    }
    /// Who listens now at each of `all` (a name, its address) of `stack`, which no daemon runs. A test's host says nobody:
    /// what else runs on the machine is not its business.
    fn who_is_there(
        &self,
        stack: &str,
        all: Vec<(String, String)>,
    ) -> std::collections::BTreeMap<String, String> {
        doze_daemon::not_ours::who_is_there(stack, all)
    }
    /// The time now, for what a follow redraws ("sleeps in 4m"). A test's clock stands still.
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
    /// Takes Ctrl-C and SIGTERM over for a command that follows the daemon until stopped, so it ends cleanly
    /// (its last line written, exit 0). Only such a command asks; for the rest Ctrl-C ends the process as usual.
    fn watch_interrupt(&self) -> Interrupt {
        Interrupt::never()
    }
    /// Whether the reader of standard output has gone (`| head` that has its lines): a follow ends then, though it has
    /// nothing to write.
    fn reader_gone(&self) -> bool {
        false
    }
    /// Whether this process's own standard input and terminal may be handed to a container (`doze containers run
    /// -it`, `exec -it`): only the real process's; a test's host has none to give.
    fn hands_terminal(&self) -> bool {
        false
    }
    /// Asked between two steps of a command that stops cleanly there (`uninstall`): whether the person pressed Ctrl-C.
    fn stopped(&self, interrupt: &Interrupt) -> bool {
        interrupt.raised()
    }
    /// Asks the person at the terminal a yes-or-no question (the question is already on stderr); `None` when there
    /// is no one to ask.
    fn ask(&self) -> Option<bool> {
        None
    }
    /// [`Host::ask`], with Ctrl-C (`interrupt`, from [`Host::watch_interrupt`]) read as "no": a command that has
    /// something to undo after a "no" (`sync`'s daemon started for it) asks this way, so Ctrl-C does not end it first.
    fn ask_or(&self, interrupt: &Interrupt) -> Option<bool> {
        let _ = interrupt;
        self.ask()
    }
    /// Reads one line the person types at the terminal (the question is already written), without its newline;
    /// `None` when there is no one to ask or the input ended (`init --wizard`).
    fn read_line(&self) -> Option<String> {
        None
    }
    /// [`Host::run`] with `env` added to the program's environment (`doze run --env`).
    fn run_env(
        &self,
        program: &std::path::Path,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<u8> {
        let _ = env;
        self.run(program, args)
    }
    /// Runs `program` with `args`, this terminal its terminal, and gives its exit code (`doze open` hands the
    /// command to the app). Nothing is run by default: only the real process and a test's recorder do anything.
    fn run(&self, program: &std::path::Path, args: &[String]) -> io::Result<u8> {
        let _ = (program, args);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "nothing is run here",
        ))
    }
    /// What the Doze app's stacks would get as their `PATH` when the app runs without a person's (started at login):
    /// the login shell asked now (`doze_os::shell_env::look`). `None` asks nothing: a test's host, whose doctor says
    /// nothing of it.
    fn shell_env(&self) -> Option<doze_os::shell_env::Found> {
        None
    }
    /// The folders an installed Doze.app is looked for in: on a Mac `~/Applications` and `/Applications`.
    fn applications(&self) -> Vec<PathBuf> {
        if !crate::platform::os_arch().starts_with("darwin") {
            return Vec::new();
        }
        let mut out: Vec<PathBuf> = std::env::home_dir()
            .map(|h| h.join("Applications"))
            .into_iter()
            .collect();
        out.push(PathBuf::from("/Applications"));
        out
    }
    /// Where the machine's system files are (`/etc/resolver`, the launchd job, …): the real ones, or a test's
    /// temporary root, so nothing a test does reads or writes the machine's.
    fn setup_paths(&self) -> doze_names::setup::Paths {
        doze_names::setup::Paths::system()
    }
    /// Runs the one privileged script of a setup, trust or repair as root: under sudo on this terminal, or, with
    /// `prompt`, behind the system's administrator prompt (the app's way). Nothing is run by default: only the real
    /// process and a test's recorder do anything.
    fn privileged(&self, plan: &doze_names::setup::Plan, prompt: bool) -> Result<(), Refused> {
        let _ = (plan, prompt);
        Err(Refused::Unsupported)
    }
    /// A system file's path (`/var/run/docker.sock`, a systemd unit): the real one, or under a test's temporary root.
    fn system_file(&self, path: &str) -> PathBuf {
        PathBuf::from(path)
    }
    /// Runs `program` with `args` to its end and gives its exit code and standard output (`doze-containerd --doctor
    /// --json`, `docker --version`). Nothing is run by default: only the real process does.
    fn output(&self, program: &std::path::Path, args: &[String]) -> io::Result<(i32, Vec<u8>)> {
        let _ = (program, args);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "nothing is run here",
        ))
    }
    /// How long a repair waits for the network daemon launchd starts a beat after the script returns.
    fn settle(&self) -> std::time::Duration {
        std::time::Duration::from_secs(6)
    }
    /// The person's own doze home (`~/.doze`), from the user database, never from `HOME` (under sudo it can be root's):
    /// the home whose roots, and those of the homes it records, are never leftovers.
    fn person_home(&self) -> Option<PathBuf> {
        doze_names::known_homes::person_home()
    }
    /// Which start of the computer this is ([`doze_os::identity::boot_id`]). A test's host says so, or nothing.
    fn boot_id(&self) -> Option<String> {
        None
    }
    /// Where the system looks for what starts at the person's login. `None`, as for a test's host that was given no folder
    /// of its own: nothing is put there, and nothing is looked for.
    fn login_items(&self) -> Option<LoginItems> {
        None
    }
    /// This user's doze programs that run now, on Windows none. A test's host has only the ones it was given: the person's
    /// own daemons and app run on the same machine.
    ///
    /// # Errors
    /// The processes could not be looked at: nothing is known.
    fn processes(&self) -> io::Result<Vec<Process>> {
        if doze_os::guard::kept_from_the_machine() {
            return Ok(Vec::new());
        }
        Process::own()
    }
    /// The domains the system's resolver configuration lists now (macOS: `scutil --dns`, what configd has taken up
    /// from /etc/resolver), asked as the person after a script wrote routes; `None` when there is no way to ask. Only
    /// the real process asks the machine; a test's host answers for it.
    fn dns_listed(&self) -> Option<Vec<String>> {
        None
    }
    /// Asks doze's repair helper (`doze_names::fixd`) to do one of its verbs, with no prompt: only the real process
    /// asks the machine's; by default, and on a test's host unless it says otherwise, there is none.
    fn fixd(&self, verb: doze_names::fixd::Verb) -> doze_names::fixd_client::Asked {
        let _ = verb;
        doze_names::fixd_client::Asked::NotInstalled
    }
}

/// The folders the system reads at a person's login, and what does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoginItems {
    /// The person's own folder.
    pub home: PathBuf,
    /// `$XDG_CONFIG_HOME`.
    pub config: Option<PathBuf>,
    pub session: doze_os::after_restart::Session,
}

/// A program that runs: its arguments, itself first, and the environment it was started with (empty where the system does
/// not show it).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

impl Process {
    /// This user's processes whose program is one of doze's by its name.
    fn own() -> io::Result<Vec<Process>> {
        use doze_os::identity;
        let of = |pid: u32| {
            let args = identity::arguments(pid)?;
            let name = Path::new(args.first()?).file_name()?.to_string_lossy();
            matches!(name.as_ref(), "doze" | "doze-app").then(|| Process {
                pid,
                env: identity::environment(pid).unwrap_or_default(),
                args,
            })
        };
        Ok(identity::own()?.into_iter().filter_map(of).collect())
    }

    /// A variable it was started with (unset and empty are the same).
    #[must_use]
    pub fn var(&self, name: &str) -> Option<&str> {
        let set = self.env.iter().find(|(n, _)| n == name);
        set.map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())
    }
}

/// Why a privileged script did not run, or did not finish; and what a cancelled prompt says.
pub use doze_names::setup::{CANCELLED, Refused};

/// What the real process runs root's script with; a test gives it a stand-in for sudo.
#[doc(hidden)]
pub use crate::machine::root_part;

/// The variable the app sets on the doze commands it runs, so their privileged step asks with the system's prompt
/// instead of sudo (Go `adminprompt.Env`).
pub const PROMPT_ENV: &str = "DOZE_ADMIN_PROMPT";

/// Which standard streams are terminals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Terminals {
    pub stdin: bool,
    pub stdout: bool,
    pub stderr: bool,
}

/// One run's surroundings.
pub struct Ctx<'a> {
    pub host: &'a dyn Host,
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    pub term: Terminals,
    pub home: PathBuf,
    pub cwd: PathBuf,
    pub registry: registry::Config,
    pub now: SystemTime,
}

impl std::fmt::Debug for Ctx<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ctx")
            .field("term", &self.term)
            .field("home", &self.home)
            .field("cwd", &self.cwd)
            .finish_non_exhaustive()
    }
}

impl Ctx<'_> {
    /// A variable that is set to something.
    pub fn var(&self, name: &str) -> Option<String> {
        self.host.var(name).filter(|v| !v.is_empty())
    }

    /// The person's own folder, from the environment.
    pub(crate) fn person(&self) -> Option<PathBuf> {
        let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        self.var(var).map(PathBuf::from)
    }

    /// Whether a person is at a terminal: input and both outputs are one.
    pub fn interactive(&self) -> bool {
        self.term.stdin && self.term.stdout && self.term.stderr
    }

    /// Seconds since the epoch, for the state files.
    pub fn unix_now(&self) -> u64 {
        self.now
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }
}

/// The version of this doze: set by the release build (`DOZE_VERSION`), `dev` otherwise.
pub const VERSION: &str = match option_env!("DOZE_VERSION") {
    Some(v) => v,
    None => "dev",
};

/// The version every surface shows: the release, or `preview · <commit>` (`preview` when the build named no commit)
/// for a build that is not a release, never a made-up number such as the crate's 0.0.0.
pub fn shown_version() -> String {
    match (option_env!("DOZE_VERSION"), COMMIT) {
        (Some(v), _) => v.to_owned(),
        // A full hash is cut to nine characters; a short one (with `-dirty`, say) is kept whole.
        (None, Some(c)) if c.len() > 16 => format!("preview · {}", c.get(..9).unwrap_or(c)),
        (None, Some(c)) => format!("preview · {c}"),
        (None, None) => "preview".to_owned(),
    }
}

/// What `doze version` and the app's About say under the version of a beta; nothing for any other doze.
pub fn beta_note() -> Option<&'static str> {
    note_of(VERSION)
}

fn note_of(version: &str) -> Option<&'static str> {
    doze_module_proto::version::beta(version)
        .then_some("This is a beta. doze update finds the next one, and then the final release.")
}

/// What About and `doze update` say of a build that is not a release, in place of any newer release: `development build
/// · <commit>`, the commit as [`shown_version`] cuts it.
pub fn development_build() -> String {
    match shown_version().split_once(" · ") {
        Some((_, commit)) => format!("development build · {commit}"),
        None => "development build".to_owned(),
    }
}

/// Which doze this is, as `doze --json version` and a stack's daemon (in its hello) say it: one value, so the app's
/// and `doze status`'s "older doze" verdict compares like with like.
pub fn build() -> doze_control::Build {
    doze_control::Build {
        version: VERSION.to_owned(),
        protocol: doze_module_proto::version::CURRENT.major,
        commit: COMMIT.unwrap_or_default().to_owned(),
    }
}

/// The source commit this doze was built from: set by the release build (`DOZE_COMMIT`), `None` otherwise.
pub const COMMIT: Option<&str> = match option_env!("DOZE_COMMIT") {
    Some(c) if !c.is_empty() => Some(c),
    _ => None,
};

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_beta_says_that_it_is_one() {
        assert!(super::note_of("0.4.0-beta.1").is_some_and(|n| n.contains("beta")));
        assert_eq!(super::note_of("0.4.0"), None);
        assert_eq!(super::note_of("dev"), None);
    }
}
