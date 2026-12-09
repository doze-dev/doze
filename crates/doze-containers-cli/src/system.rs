//! The real machine, for a program whose whole command line is this library's: `dzc`, doze-containers' own
//! command, is [`process`] and nothing else. The doze CLI does not use this; it answers [`Host`] with its own (the
//! system's prompt for root, its downloads).
//!
//! What it does and does not do: the environment, this program's path, another program's output, a question read
//! from the terminal, Ctrl-C and SIGTERM taken over for a follow (`status -w`, `logs -f`: a second one ends the
//! process, 130), and a step as root through `sudo` in the terminal it was typed in. It downloads nothing: `install`
//! on Linux takes `--from FILE` (a package installed `dzc` with its engine anyway).

use crate::{Host, Invocation, Io, Problem, Terminals};
use doze_containers_view::root;
use std::ffi::OsString;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
        let out = Command::new(program)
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

    fn interrupt(&self) -> Box<dyn Fn() -> bool> {
        let flag = interrupt_flag();
        Box::new(move || flag.load(std::sync::atomic::Ordering::SeqCst))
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
        crate::terminal::size()
    }

    fn privileged(&self, what: &str, script: &str) -> Result<(), Problem> {
        if !self.asks {
            return Err(root::no_terminal(what));
        }
        let status = Command::new("sudo")
            .arg("-p")
            .arg(root::sudo_prompt(what))
            .args(["/bin/sh", "-c", script])
            .status()
            .map_err(|e| root::no_sudo(what, &e.to_string()))?;
        if status.success() {
            Ok(())
        } else {
            Err(root::failed(what, status.code()))
        }
    }
}

/// Ctrl-C and SIGTERM, from now on: the first raises the flag (the follow ends itself, its last line written), a
/// second ends the process with 130, as Ctrl-C twice ends anything.
#[cfg(unix)]
fn interrupt_flag() -> std::sync::Arc<std::sync::atomic::AtomicBool> {
    use signal_hook::consts::{SIGINT, SIGTERM};
    use signal_hook::flag;
    let raised = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    for signal in [SIGINT, SIGTERM] {
        // In this order: the shutdown is armed only once the flag is already up, so the first signal only raises it.
        let _ = flag::register_conditional_shutdown(signal, 130, std::sync::Arc::clone(&raised));
        let _ = flag::register(signal, std::sync::Arc::clone(&raised));
    }
    raised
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

/// Runs this process's command line as `inv`'s program (`dzc`) on this machine and gives the exit code: the whole of
/// a standalone program's `main`. `version` is the program's own (the hello, `--version`).
#[must_use]
pub fn process(inv: &Invocation, version: &str) -> u8 {
    let term = Terminals {
        stdin: io::stdin().is_terminal(),
        stdout: io::stdout().is_terminal(),
        stderr: io::stderr().is_terminal(),
    };
    let system = System::new(term);
    let argv: Vec<OsString> = std::env::args_os().collect();
    let (mut out, mut err) = (io::stdout().lock(), io::stderr());
    let home = home(&system);
    let mut io = Io {
        host: &system,
        out: &mut out,
        err: &mut err,
        term,
        home: home.clone().unwrap_or_default(),
        version,
    };
    let code = match home {
        Some(_) => crate::main(argv, inv, &mut io),
        None => crate::standalone::refuse(&mut io, root::no_home()),
    };
    let _ = io.out.flush();
    code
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
