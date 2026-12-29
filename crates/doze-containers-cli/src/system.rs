//! The real machine, for a program whose whole command line is this library's: `dzc`, doze-containers' own
//! command, is [`process`] and nothing else. The doze CLI does not use this; it answers [`Host`] with its own (the
//! system's prompt for root, its downloads).
//!
//! What it does and does not do: the environment, this program's path, another program's output, a question read
//! from the terminal, Ctrl-C and SIGTERM taken over for a follow (`status -w`, `logs -f`; one that the command
//! does not look at ends the process at the next, 130), a step as root through `sudo` in the terminal it was typed in, and a download, which the system's
//! `curl` does ([`download`]): `install` on Linux fetches its own release's engine.

#[cfg(unix)]
use crate::Signal;
use crate::{Host, Invocation, Io, Problem, Terminals};
use doze_containers_view::root;
use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

#[cfg(unix)]
mod download;

/// Where doze-containers' releases are: `engine/v<version>` on its own repository.
pub const RELEASES: &str = "https://github.com/doze-dev/doze-containers/releases/download";

/// This process's machine.
#[derive(Debug, Clone, Copy, Default)]
pub struct System {
    /// Whether a person can be asked (stdin and stderr are terminals): sudo is run only then.
    asks: bool,
}

impl System {
    /// The machine, knowing which of its streams are terminals.
    #[must_use]
    pub fn new(term: Terminals) -> System {
        System {
            asks: term.stdin && term.stderr,
        }
    }
}

impl Host for System {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn exe(&self) -> Option<PathBuf> {
        std::env::current_exe().ok()?.canonicalize().ok()
    }

    fn output(&self, program: &Path, args: &[String]) -> io::Result<(i32, Vec<u8>)> {
        let out = doze_os::start::program(program)
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        Ok((out.status.code().unwrap_or(-1), out.stdout))
    }

    fn ask(&self) -> Option<bool> {
        let line = self.read_line()?;
        Some(matches!(line.trim().to_lowercase().as_str(), "y" | "yes"))
    }

    fn read_line(&self) -> Option<String> {
        let mut line = String::new();
        match io::stdin().read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(line.trim_end_matches(['\n', '\r']).to_owned()),
        }
    }

    #[cfg(unix)]
    fn fetch(&self, url: &str, limit: u64) -> Result<Vec<u8>, String> {
        download::by_curl(Path::new("curl"), url, limit)
    }

    fn interrupt(&self) -> Box<dyn Fn() -> bool> {
        let flag = interrupt_flag();
        Box::new(move || flag.swap(false, std::sync::atomic::Ordering::SeqCst))
    }

    #[cfg(unix)]
    fn signals(&self) -> Box<dyn Fn() -> Option<Signal>> {
        signals()
    }

    fn reader_gone(&self) -> bool {
        doze_os::reader::gone()
    }

    fn stdin(&self) -> Option<Box<dyn io::Read + Send>> {
        Some(Box::new(io::stdin()))
    }

    #[cfg(unix)]
    fn raw_terminal(&self) -> Option<Box<dyn Send>> {
        if !self.asks {
            return None;
        }
        crate::terminal::raw().map(|r| Box::new(r) as Box<dyn Send>)
    }

    #[cfg(unix)]
    fn terminal_size(&self) -> Option<(u16, u16)> {
        doze_os::terminal::size()
    }

    #[cfg(target_os = "macos")]
    fn names_machine(&self, home: &Path) -> Option<doze_doctor::Machine> {
        use doze_names::setup::{By, Daemon, Setup};
        let setup = Setup {
            home: home.to_path_buf(),
            by: By::Containers,
            ..Setup::native(Daemon {
                program: self.exe()?,
                args: vec![doze_names::HELPER_ARG.to_owned()],
            })
        };
        Some(doze_doctor::Machine {
            setup,
            zone_off: doze_doctor::zone_off(self.var(doze_names::ENV_ZONE).as_deref()),
            homes: doze_doctor::other_homes(doze_names::known_homes::person_home(), home),
        })
    }

    #[cfg(target_os = "macos")]
    fn names_plan(
        &self,
        plan: &doze_names::setup::Plan,
        what: &str,
    ) -> Result<(), doze_names::setup::Refused> {
        use doze_names::setup::{Refused, run_as_user, run_parts};
        doze_os::guard::real_machine("a names setup (sudo, or macOS's own dialog)");
        if !self.asks {
            return Err(Refused::Unsupported);
        }
        run_parts(
            plan,
            |part, script| {
                crate::to_stderr(&format!("  {}\n", part.asking()));
                run_as_user(script, part)
            },
            |plan| {
                self.root(what, &plan.script)
                    .map_err(|(p, began)| match began {
                        true => Refused::Failed(p.message),
                        false => Refused::NotBegun(p.message),
                    })
            },
        )
    }

    #[cfg(target_os = "macos")]
    fn names_repair(&self, verb: doze_names::fixd::Verb) -> doze_names::fixd_client::Asked {
        doze_names::fixd_client::ask(verb)
    }

    fn privileged(&self, what: &str, script: &str) -> Result<(), Problem> {
        self.root(what, script).map_err(|(why, _)| *why)
    }
}

impl System {
    /// Runs `script` as root; why it did not go through, and whether it began.
    fn root(&self, what: &str, script: &str) -> Result<(), (Box<Problem>, bool)> {
        if !self.asks {
            return Err((Box::new(root::no_terminal(what)), false));
        }
        let mut sudo = doze_os::start::program("sudo");
        sudo.arg("-p").arg(root::sudo_prompt(what));
        let (why, began) = match doze_os::privilege::begun::run(sudo, script) {
            Ok((ended, _)) if ended.success() => return Ok(()),
            Ok((ended, true)) => (root::failed(what, ended.code()), true),
            Ok((_, false)) => (root::refused(what), false),
            Err(e) => (root::no_sudo(what, &e.to_string()), false),
        };
        Err((Box::new(why), began))
    }
}

/// Ctrl-C and SIGTERM, from now on: one raises the flag, which the command takes down when it looks (a follow then ends
/// itself, its last line written). A second that finds the flag still up ends the process with 130: the command is stuck.
#[cfg(unix)]
fn interrupt_flag() -> std::sync::Arc<std::sync::atomic::AtomicBool> {
    use signal_hook::consts::{SIGINT, SIGTERM};
    use signal_hook::flag;
    let raised = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let heard = |signal: &i32| !doze_os::signal::ignored(*signal);
    for signal in [SIGINT, SIGTERM].into_iter().filter(heard) {
        // In this order: the shutdown is armed only once the flag is already up, so the first signal only raises it.
        let _ = flag::register_conditional_shutdown(signal, 130, std::sync::Arc::clone(&raised));
        let _ = flag::register(signal, std::sync::Arc::clone(&raised));
    }
    raised
}

/// What asks this process to end, taken over from now on: a session puts its terminal right first, and `run` passes it on to
/// its program. As with Ctrl-C elsewhere, a second of a kind before the first was looked at ends the process. One that is
/// ignored already (`nohup`, a script's `&`) stays so.
#[cfg(unix)]
pub fn signals() -> Box<dyn Fn() -> Option<Signal>> {
    use signal_hook::flag;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let flags = Signal::ALL.map(|signal| {
        let raised = Arc::new(AtomicBool::new(false));
        let (number, code) = (signal.number(), i32::from(signal.exit()));
        if !doze_os::signal::ignored(number) {
            let _ = flag::register_conditional_shutdown(number, code, Arc::clone(&raised));
            let _ = flag::register(number, Arc::clone(&raised));
        }
        (signal, raised)
    });
    Box::new(move || {
        let mut all = flags.iter();
        let came = all.find(|(_, raised)| raised.swap(false, Ordering::SeqCst))?;
        Some(came.0)
    })
}

#[cfg(not(unix))]
fn interrupt_flag() -> std::sync::Arc<std::sync::atomic::AtomicBool> {
    std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false))
}

/// The Doze home the engine is under: `DOZE_HOME`, else `~/.doze` (the same rule as the engine's and doze's).
#[must_use]
pub fn home(host: &dyn Host) -> Option<PathBuf> {
    let set = |name: &str| host.var(name).filter(|v| !v.is_empty());
    set("DOZE_HOME")
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|h| Path::new(&h).join(".doze")))
}

/// The network helper and the repair helper names setup installs are copies of this program (as they are of doze): launchd
/// starts them with doze-names' words, which are answered before anything else. `None`: a command line of a person's.
#[cfg(target_os = "macos")]
fn as_helper() -> Option<u8> {
    let argv: Vec<OsString> = std::env::args_os().collect();
    let word = argv.get(1)?;
    let rest = argv.get(2..).unwrap_or_default();
    if word == doze_names::HELPER_ARG {
        return Some(doze_names::netd::main(rest, "dzc", "dzc doctor"));
    }
    if word == doze_names::fixd::ARG {
        let args: Vec<String> = rest
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        return Some(doze_names::fixd::serve(&args));
    }
    None
}

/// Runs this process's command line as `inv`'s program (`dzc`) on this machine and gives the exit code: the whole of
/// a standalone program's `main`. `version` is the program's own (the hello, `--version`).
#[must_use]
pub fn process(inv: &Invocation, version: &str) -> u8 {
    #[cfg(target_os = "macos")]
    if let Some(code) = as_helper() {
        return code;
    }
    let term = Terminals {
        stdin: io::stdin().is_terminal(),
        stdout: io::stdout().is_terminal(),
        stderr: io::stderr().is_terminal(),
    };
    let system = System::new(term);
    // Under sudo on a Mac, dzc goes on as the person: the engine, its launchd job and the names' files are theirs, and
    // the steps that need root ask for it themselves.
    #[cfg(target_os = "macos")]
    let refused = doze_os::privilege::as_person().err();
    #[cfg(not(target_os = "macos"))]
    let refused: Option<io::Error> = None;
    let argv: Vec<OsString> = std::env::args_os().collect();
    let mut out = io::LineWriter::new(crate::stdout());
    let mut err = io::stderr();
    let home = home(&system);
    let mut io = Io {
        host: &system,
        out: &mut out,
        err: &mut err,
        term,
        home: home.clone().unwrap_or_default(),
        version,
    };
    let code = match (home, refused) {
        (_, Some(why)) => crate::standalone::refuse(&mut io, root::not_you(&why.to_string())),
        (Some(_), None) => crate::main(argv, inv, &mut io),
        (None, None) => crate::standalone::refuse(&mut io, root::no_home()),
    };
    let _ = out.flush();
    out.get_ref().exit(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Vars(HashMap<&'static str, &'static str>);
    impl Host for Vars {
        fn var(&self, name: &str) -> Option<String> {
            self.0.get(name).map(|v| (*v).to_owned())
        }
    }

    #[test]
    fn the_home_is_doze_home_else_dot_doze_under_home() {
        let vars = |v: &[(&'static str, &'static str)]| Vars(v.iter().copied().collect());
        let both = vars(&[("DOZE_HOME", "/d"), ("HOME", "/u")]);
        assert_eq!(home(&both), Some(PathBuf::from("/d")));
        let empty_doze = vars(&[("DOZE_HOME", ""), ("HOME", "/u")]);
        assert_eq!(home(&empty_doze), Some(PathBuf::from("/u/.doze")));
        assert_eq!(home(&vars(&[])), None);
    }

    #[test]
    fn releases_are_the_engines_own_and_root_is_never_asked_without_a_terminal() {
        let s = System::new(Terminals::default());
        assert_eq!(
            s.releases("0.1.0"),
            "https://github.com/doze-dev/doze-containers/releases/download/engine/v0.1.0"
        );
        let refused = s.privileged("remove Doze Containers", "true");
        assert_eq!(refused, Err(root::no_terminal("remove Doze Containers")));
    }
}
