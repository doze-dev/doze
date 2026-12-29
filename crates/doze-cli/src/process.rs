//! A run on the real process: it fills [`crate::run`]'s surroundings from this process (the environment, the terminals,
//! the doze home, the official registry) and gives the exit code. Both programs that carry the CLI call it: the `doze`
//! binary (`src/main.rs`) and the desktop app, where `doze-app <command>` is the CLI.

use crate::after_restart;
use crate::ctx::{LoginItems, Refused};
use crate::diag::{Diagnostic, ids};
use crate::registry::{self, signed};
use crate::{Ctx, Host, Terminals};
use doze_names::setup::Plan;
use doze_os::after_restart::Session;
use doze_os::interrupt::Interrupt;
use std::ffi::OsString;
use std::io::{self, BufWriter, IsTerminal, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::SystemTime;

/// Which start of the computer a test plays, and the folder it has for login items. Neither is read outside of one.
const TEST_BOOT: &str = "DOZE_TEST_BOOT";
const TEST_LOGIN: &str = "DOZE_TEST_LOGIN";

impl Process {
    /// The folder a test gave this run for a person's own, never outside of a test.
    fn test_login(&self) -> Option<PathBuf> {
        let folder = self.var(TEST_LOGIN).filter(|v| !v.is_empty());
        folder
            .filter(|_| doze_os::guard::kept_from_the_machine())
            .map(PathBuf::from)
    }
}

/// The real machine.
#[derive(Debug)]
pub(crate) struct Process;

impl Host for Process {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn hands_terminal(&self) -> bool {
        true
    }

    fn shell_env(&self) -> Option<doze_os::shell_env::Found> {
        Some(doze_os::shell_env::look(true))
    }

    fn env_lookup(&self) -> doze_hcl::funcs::EnvLookup {
        crate::ctx::process_env()
    }

    fn open_url(&self, url: &str) -> io::Result<()> {
        doze_os::browse::open(url)
    }

    fn spawn_background(&self, args: &[&str]) -> io::Result<()> {
        let mut cmd = doze_os::start::program(std::env::current_exe()?);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        doze_os::detach::spawn_detached(cmd).map(drop)
    }

    fn exe(&self) -> Option<PathBuf> {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.canonicalize().ok())
    }

    fn person_home(&self) -> Option<PathBuf> {
        match self.test_login() {
            Some(home) => Some(home.join(".doze")),
            None => doze_names::known_homes::person_home(),
        }
    }

    fn boot_id(&self) -> Option<String> {
        // A test says which start of the computer it plays: nobody restarts one for it.
        let played = self
            .var(TEST_BOOT)
            .filter(|_| doze_os::guard::kept_from_the_machine());
        played.or_else(doze_os::identity::boot_id)
    }

    fn login_items(&self) -> Option<LoginItems> {
        let folder = |name| self.var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        if doze_os::guard::kept_from_the_machine() {
            return self.test_login().map(|home| LoginItems {
                home,
                config: None,
                session: Session {
                    systemd: true,
                    desktop: false,
                },
            });
        }
        Some(LoginItems {
            home: folder("HOME")?,
            config: folder("XDG_CONFIG_HOME"),
            session: Session::now(|name| self.var(name).filter(|v| !v.is_empty())),
        })
    }

    fn output(&self, program: &std::path::Path, args: &[String]) -> io::Result<(i32, Vec<u8>)> {
        let out = doze_os::start::program(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()?;
        Ok((out.status.code().unwrap_or(-1), out.stdout))
    }

    fn watch_interrupt(&self) -> Interrupt {
        Interrupt::watch().unwrap_or_else(|_| Interrupt::never())
    }

    fn reader_gone(&self) -> bool {
        doze_os::reader::gone()
    }

    fn ask(&self) -> Option<bool> {
        let mut answer = String::new();
        io::stdin().read_line(&mut answer).ok()?;
        Some(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
    }

    fn ask_or(&self, interrupt: &Interrupt) -> Option<bool> {
        answer(
            || {
                let mut line = String::new();
                io::stdin().read_line(&mut line).map(|_| line)
            },
            interrupt,
        )
    }

    fn run(&self, program: &std::path::Path, args: &[String]) -> io::Result<u8> {
        self.run_env(program, args, &[])
    }

    fn run_env(
        &self,
        program: &std::path::Path,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<u8> {
        // The command runs in the foreground as a shell's job (`doze_os::foreground`): Ctrl-C at the terminal is the
        // command's alone (a shell cancels its query and stays), and a SIGINT or SIGTERM sent to doze by another
        // process (an IDE's stop) is passed on to it, once. doze waits for it and gives its code. Go's `doze run` died
        // on Ctrl-C, leaving a command that stays without doze. One ended by a signal gives 128 + it (130).
        // start:as-is, the person's own files go with it (`doze run diff <(a) <(b)`), and this doze runs one thing.
        let mut cmd = Command::new(program);
        cmd.args(args).envs(env.iter().map(|(k, v)| (k, v)));
        let status = doze_os::foreground::run(cmd)?;
        Ok(doze_os::process::exit_code(&status))
    }

    fn read_line(&self) -> Option<String> {
        let mut line = String::new();
        match io::stdin().read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line.trim_end_matches(['\n', '\r']).to_owned()),
        }
    }

    fn dns_listed(&self) -> Option<Vec<String>> {
        doze_names::trust_store::listed_domains()
    }

    fn fixd(&self, verb: doze_names::fixd::Verb) -> doze_names::fixd_client::Asked {
        doze_names::fixd_client::ask(verb)
    }

    fn privileged(&self, plan: &Plan, prompt: bool) -> Result<(), Refused> {
        crate::machine::run_as_root(plan, prompt)
    }
}

/// A yes-or-no answer read by `read` (on a thread of its own: a read of the terminal cannot be broken off), or "no" as
/// soon as `interrupt` is raised; `None` when the input cannot be read.
fn answer(
    read: impl FnOnce() -> io::Result<String> + Send + 'static,
    interrupt: &Interrupt,
) -> Option<bool> {
    use std::sync::mpsc::{RecvTimeoutError, channel};
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("doze-ask".into())
        .spawn(move || {
            let _ = tx.send(read());
        })
        .ok()?;
    loop {
        match rx.recv_timeout(std::time::Duration::from_millis(50)) {
            Ok(Ok(line)) => {
                return Some(matches!(line.trim().to_lowercase().as_str(), "y" | "yes"));
            }
            Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) if interrupt.raised() => {
                // The question's line is left open by the person's ^C: end it.
                let _ = writeln!(io::stderr());
                return Some(false);
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// The repair helper's two words, before anything else: `--doze-fixd` is fixd itself (launchd starts the same copy
/// with it when someone connects to its socket: it reads nothing of the environment or a home, takes its two
/// arguments, answers and exits); `__fixd-ask` is the hidden command the machine check asks fixd with
/// (tools/machine-test/fixd-check.sh), through doze's own client, printing the reply. `None` for anything else.
fn fixd_words(argv: &[OsString]) -> Option<u8> {
    let word = argv.get(1)?;
    let args = || -> Vec<String> {
        argv.iter()
            .skip(2)
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };
    if word == doze_names::fixd::ARG {
        return Some(doze_names::fixd::serve(&args()));
    }
    if word == doze_names::fixd_client::ASK_ARG {
        let (said, code) = doze_names::fixd_client::ask_command(&args());
        let _ = writeln!(io::stdout(), "{said}");
        return Some(code);
    }
    None
}

/// `__fetch`: one download, then, apart from it, the documentation this machine lacks for a module it fetched or used.
fn fetch() -> u8 {
    let Ok((home, _, registry)) = surroundings() else {
        return 1;
    };
    // Best effort and detached: `up` does not wait for documentation, and fails for nothing it lacks.
    crate::fetch_child::serve_then(&home, registry, |module| {
        let _ = Process.spawn_background(&["__refresh", "--module", module]);
    })
}

/// `__after-restart`: what is due is brought back by another run of this program, in the environment of the person's login
/// shell, whatever is on the `PATH` already: the system starts this one with next to none, and the projects' programs are to
/// find what they find when they are started from a terminal.
fn after_restart(argv: &[OsString]) -> u8 {
    let Ok((home, cwd, registry)) = surroundings() else {
        return 1;
    };
    if !argv.iter().any(|a| a == after_restart::GO) {
        let boot = Process.boot_id();
        let theirs = || doze_os::shell_env::whole(after_restart::SHELL_WITHIN);
        after_restart::begin(&home, boot.as_deref(), theirs, &|vars| {
            let mut go = doze_os::start::program(std::env::current_exe()?);
            go.args([after_restart::ARG, after_restart::GO]).envs(vars);
            go.stdin(Stdio::null()).status()
        });
        return 0;
    }
    let mut ctx = Ctx {
        host: &Process,
        out: &mut io::sink(),
        err: &mut io::stderr(),
        term: Terminals::default(),
        home,
        cwd,
        registry,
        now: SystemTime::now(),
    };
    after_restart::run(&mut ctx);
    0
}

/// The commands that set this machine up for the person: they keep files under their home and ask for root themselves.
const SETS_UP: [&str; 4] = ["dns-setup", "trust", "doctor", "uninstall"];

/// Whether `argv` is one of them: under sudo it goes on as the person. The containers' engine is the person's own on a
/// Mac (elsewhere a package's).
fn sets_up(argv: &[OsString]) -> bool {
    use clap::CommandFactory as _;
    let Ok(m) = crate::cli::Cli::command().try_get_matches_from(argv) else {
        return false;
    };
    m.subcommand_name()
        .is_some_and(|c| SETS_UP.contains(&c) || (cfg!(target_os = "macos") && c == "containers"))
}

/// A set-up run under sudo starts again as the person who ran it; what to say when it cannot.
fn as_person(argv: &[OsString]) -> Result<(), Diagnostic> {
    if !doze_os::privilege::is_privileged().unwrap_or(false) || !sets_up(argv) {
        return Ok(());
    }
    doze_os::privilege::as_person().map_err(|why| {
        Diagnostic::new(
            ids::SETUP_FAILED,
            format!(
                "this works on your own files, and under sudo it could not go on as you: {why}"
            ),
        )
        .fix("run it without sudo: doze asks for your password itself")
    })
}

/// Runs `argv` (`argv[0]` is the program) as this process and gives the exit code.
pub fn main(argv: Vec<OsString>) -> u8 {
    // The network daemon dns-setup installs is this program: it runs before anything else (Go `names.Helper()`).
    if argv.get(1).is_some_and(|a| a == doze_names::HELPER_ARG) {
        return doze_names::netd::main(argv.get(2..).unwrap_or_default(), "doze", "doze dns-setup");
    }
    if let Some(code) = fixd_words(&argv) {
        return code;
    }
    // The stack's daemon (`ctl::start` runs `<this program> __daemon --config <path>` detached): whatever program
    // carries the CLI is its own daemon, so the app needs no `doze` beside it.
    if argv.get(1).is_some_and(|a| a == doze_daemon::ctl::ARG) {
        let args: Vec<String> = argv
            .iter()
            .skip(2)
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        return match doze_daemon::entry::main(&args, &crate::ctx::build()) {
            std::process::ExitCode::SUCCESS => 0,
            _ => 1,
        };
    }
    // One awake container of a stack: the process the stack's engine runs for it (doze-daemon `container::run`).
    if argv
        .get(1)
        .is_some_and(|a| a == doze_daemon::container::ARG)
    {
        let args: Vec<String> = argv
            .iter()
            .skip(2)
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        return doze_daemon::container::run::main(&args);
    }
    // One download for the daemon, in a process of its own: stdin to stdout, nothing else.
    if argv.get(1).is_some_and(|a| a == crate::fetch_child::ARG) {
        return fetch();
    }
    if argv.get(1).is_some_and(|a| a == after_restart::ARG) {
        return after_restart(&argv);
    }
    let term = Terminals {
        stdin: io::stdin().is_terminal(),
        stdout: io::stdout().is_terminal(),
        stderr: io::stderr().is_terminal(),
    };
    let mut out = BufWriter::new(doze_containers_cli::stdout());
    let mut err = io::stderr();
    let exit = match as_person(&argv).and_then(|()| surroundings()) {
        Ok((home, cwd, registry)) => {
            let mut ctx = Ctx {
                host: &Process,
                out: &mut out,
                err: &mut err,
                term,
                home,
                cwd,
                registry,
                now: SystemTime::now(),
            };
            crate::run(argv, &mut ctx)
        }
        Err(d) => {
            let _ = write!(
                err,
                "error[{}]: {}\n  fix: {}\n",
                d.id.code,
                d.message,
                d.fix.unwrap_or_default()
            );
            d.id.exit
        }
    };
    let _ = out.flush();
    out.get_ref().exit(exit.code())
}

/// The doze home, the working directory and the official registry, or why there are none.
fn surroundings() -> Result<(PathBuf, PathBuf, registry::Config), Diagnostic> {
    let home = doze_os::home::doze_home().map_err(|e| {
        Diagnostic::new(
            ids::HOME_UNUSABLE,
            format!("doze has no home directory ({e})"),
        )
        .fix("set DOZE_HOME to a directory doze can write")
    })?;
    // An older doze left it open to read. One that cannot be closed stops no command: what needs the home says why.
    let _ = doze_os::home::close(&home);
    let cwd = working_dir().map_err(|e| {
        Diagnostic::new(
            ids::HOME_UNUSABLE,
            format!("the current directory can't be read ({e})"),
        )
        .fix("cd to a directory that exists")
    })?;
    let key = signed::builtin_key().ok_or_else(|| {
        Diagnostic::new(
            ids::BUG,
            "the registry key built into this doze is not a key",
        )
        .fix("doze bug")
    })?;
    let key = test_registry_key().unwrap_or(key);
    let registry = registry::Config {
        waiting: |said| {
            let mut err = io::stderr();
            // In place of the progress line that is there on a terminal.
            let clear = if err.is_terminal() { "\r\x1b[K" } else { "" };
            let _ = writeln!(err, "{clear}{said}");
        },
        ..registry::Config::new(registry::bases_from_env(), key)
    };
    Ok((home, cwd, registry))
}

/// The key a debug build trusts instead of the built-in one when `DOZE_TEST_REGISTRY_KEY` names one: tests that run
/// the real binary sign their sandbox registry with the throwaway fixture key, because nothing they could check in is
/// signed with the production key. A release build, the only kind anyone is given, has no such variable: this is
/// compiled out, and `release_ignores_the_test_key` in tests/terminal.rs holds it to that.
#[cfg(debug_assertions)]
fn test_registry_key() -> Option<ed25519_dalek::VerifyingKey> {
    signed::parse_key(&std::env::var("DOZE_TEST_REGISTRY_KEY").ok()?)
}

#[cfg(not(debug_assertions))]
fn test_registry_key() -> Option<ed25519_dalek::VerifyingKey> {
    None
}

/// The working directory as the shell names it: `$PWD` when it is this directory (through a symlink, `/tmp` on a
/// Mac), as Go's `os.Getwd` gives it, so the paths the CLI prints are the ones the person typed. The state folder no
/// longer depends on the spelling: its slug hashes the project folder's real path (#186, `doze_projects::slug`).
fn working_dir() -> io::Result<PathBuf> {
    let shell = || {
        std::env::var_os("PWD")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let look = move || -> io::Result<PathBuf> {
        let real = std::env::current_dir()?;
        Ok(match shell() {
            Some(p) if p.canonicalize().ok() == real.canonicalize().ok() => p,
            _ => real,
        })
    };
    // On a disk that does not answer the shell is believed: `doze down --now` needs no more than the name.
    crate::cmd::folder_away::within(look)
        .or_else(|| shell().map(Ok))
        .unwrap_or_else(|| Err(io::ErrorKind::TimedOut.into()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Ctrl-C while the person has not answered is "no", at once, though the read of the terminal never returns.
    #[test]
    fn ctrl_c_at_a_question_is_no() {
        let interrupt = Interrupt::never();
        let raise = interrupt.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            raise.raise();
        });
        let never_answers = || {
            std::thread::sleep(std::time::Duration::from_secs(3600));
            Ok(String::new())
        };
        let started = std::time::Instant::now();
        assert_eq!(answer(never_answers, &interrupt), Some(false));
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[test]
    fn what_sets_the_machine_up_is_the_persons_to_run() {
        let is = |line: &str| {
            let argv: Vec<OsString> = line.split(' ').map(OsString::from).collect();
            sets_up(&argv)
        };
        for line in [
            "doze dns-setup",
            "doze dns-setup --uninstall",
            "doze trust",
            "doze doctor --fix",
            "doze uninstall",
        ] {
            assert!(is(line), "{line}");
        }
        assert_eq!(is("doze containers install"), cfg!(target_os = "macos"));
        for line in ["doze", "doze up", "doze status", "doze nothing-like-it"] {
            assert!(!is(line), "{line}");
        }
    }

    #[test]
    fn an_answer_is_read_as_before() {
        let i = Interrupt::never();
        assert_eq!(answer(|| Ok("y\n".into()), &i), Some(true));
        assert_eq!(answer(|| Ok(" Yes \n".into()), &i), Some(true));
        assert_eq!(answer(|| Ok("\n".into()), &i), Some(false));
        assert_eq!(answer(|| Err(io::Error::other("closed")), &i), None);
    }
}
