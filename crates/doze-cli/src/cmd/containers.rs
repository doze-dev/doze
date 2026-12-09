//! `doze containers …` (alias `cs`): one call into `doze-containers-cli`, the library `dzc` is built from, with
//! `Invocation::doze()` so every "fix:" and "Next:" line names `doze containers …`. The library prints its own
//! result and errors (the `doze/v2` contract, the published exit codes); what it asks of the machine goes through
//! this CLI's [`Host`], so a test's host answers for it too.

use crate::cli::EngineWord;
use crate::ctx::{Ctx, Host};
use crate::diag::{Diagnostic, ids};
use crate::machine;
use crate::output::{Done, Mode, Outcome};
use crate::view::View;
use doze_containers_cli::args::Containers;
use doze_containers_cli::{Code, Globals, Invocation, Io, Problem, Terminals};
use doze_names::setup::{Plan, Shell};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The engine release this doze is pinned to: `engine X.Y.Z`, then that release's `SHA256SUMS` lines
/// (`tools/engine-pin.ts` writes it). `doze containers install` fetches that release on Linux, checked against these
/// sums, from doze-containers' own release (`engine/vX.Y.Z`), never doze's.
pub(crate) const ENGINE_PIN: &str = include_str!("../../../../packaging/containers-engine.pin");

/// How long the engine's download may take in all (it is tens of MB).
const DOWNLOAD: Duration = Duration::from_secs(600);

/// The help of `doze containers`: the whole command on one screen.
pub(crate) fn help() -> String {
    doze_containers_cli::help(&Invocation::doze())
}

/// `doze engine …`: the proposal's word, never shipped. Exit 2 with the command it is now.
pub(crate) fn engine_word(w: &EngineWord) -> Outcome {
    let rest = w.rest.join(" ");
    let now = format!("doze containers engine {rest}")
        .trim_end()
        .to_owned();
    Err(Diagnostic::new(
        ids::ENGINE_WORD,
        "there is no `doze engine`: the containers engine's commands are `doze containers engine …`",
    )
    .fix(now))
}

/// What the library asks of the machine, answered by this CLI's host.
struct Machine<'a> {
    host: &'a dyn Host,
    /// The privileged step asks with the system's prompt (the app set it) instead of sudo.
    prompt: bool,
}

impl doze_containers_cli::Host for Machine<'_> {
    fn var(&self, name: &str) -> Option<String> {
        self.host.var(name)
    }
    fn now(&self) -> std::time::SystemTime {
        self.host.now()
    }
    fn exe(&self) -> Option<PathBuf> {
        self.host.exe()
    }
    fn utc_offset(&self) -> Option<i32> {
        let zone = crate::clock::zone(self.host.var("TZ").as_deref());
        let now = jiff::Timestamp::try_from(self.host.now()).ok()?;
        Some(zone.to_offset(now).seconds())
    }
    fn system_file(&self, path: &str) -> PathBuf {
        self.host.system_file(path)
    }
    fn output(&self, program: &Path, args: &[String]) -> std::io::Result<(i32, Vec<u8>)> {
        self.host.output(program, args)
    }
    fn ask(&self) -> Option<bool> {
        self.host.ask()
    }
    fn read_line(&self) -> Option<String> {
        self.host.read_line()
    }
    fn interrupt(&self) -> Box<dyn Fn() -> bool> {
        let interrupt = self.host.watch_interrupt();
        Box::new(move || interrupt.raised())
    }
    fn privileged(&self, what: &str, script: &str) -> Result<(), Problem> {
        let plan = Plan::root(what, Shell::Sh, script);
        self.host.privileged(&plan, self.prompt).map_err(|r| {
            let d = machine::refused(&r, &plan);
            Problem {
                code: Code::of(d.id.code, d.id.exit.code(), d.id.exit.kind()),
                message: d.message,
                notes: d.notes,
                fix: d.fix,
                plain: false,
            }
        })
    }
    fn fetch(&self, url: &str, limit: u64) -> Result<Vec<u8>, String> {
        crate::http::get_up_to(url, DOWNLOAD, limit).map_err(|f| match f {
            crate::http::Failure::Unreachable(why) => why,
            crate::http::Failure::Status(s) => format!("it answered {s}"),
        })
    }
    fn engine_pin(&self) -> Option<String> {
        Some(ENGINE_PIN.to_owned())
    }
    fn stdin(&self) -> Option<Box<dyn std::io::Read + Send>> {
        self.host
            .hands_terminal()
            .then(|| Box::new(std::io::stdin()) as Box<dyn std::io::Read + Send>)
    }
    #[cfg(unix)]
    fn raw_terminal(&self) -> Option<Box<dyn Send>> {
        if !self.host.hands_terminal() {
            return None;
        }
        doze_containers_cli::terminal::raw().map(|r| Box::new(r) as Box<dyn Send>)
    }
    #[cfg(unix)]
    fn terminal_size(&self) -> Option<(u16, u16)> {
        self.host
            .hands_terminal()
            .then(doze_containers_cli::terminal::size)
            .flatten()
    }
}

fn io<'a>(ctx: &'a mut Ctx<'_>, machine: &'a Machine<'_>) -> Io<'a> {
    Io {
        host: machine,
        out: &mut *ctx.out,
        err: &mut *ctx.err,
        term: Terminals {
            stdin: ctx.term.stdin,
            stdout: ctx.term.stdout,
            stderr: ctx.term.stderr,
        },
        home: ctx.home.clone(),
        version: crate::ctx::VERSION,
    }
}

/// `dzc …` over this CLI's host (see [`crate::dzc`]).
pub(crate) fn dzc(argv: Vec<std::ffi::OsString>, ctx: &mut Ctx<'_>) -> u8 {
    let machine = Machine {
        host: ctx.host,
        prompt: machine::prompt(ctx),
    };
    doze_containers_cli::main(argv, &Invocation::dzc(), &mut io(ctx, &machine))
}

/// Runs the command in the library. It has printed everything by the time it returns; what is left is its exit code.
pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, c: &Containers) -> Done {
    let machine = Machine {
        host: ctx.host,
        prompt: machine::prompt(ctx),
    };
    let globals = Globals {
        yes: mode.yes,
        quiet: mode.quiet,
        no_color: mode.no_color,
    };
    let code = doze_containers_cli::run(c, &globals, &Invocation::doze(), &mut io(ctx, &machine));
    Done::ok(View::Exited(code))
}

#[cfg(test)]
mod tests {
    /// The pin is a published engine release: its version, then a checksum for every file `install` and the app's
    /// bundle take from it, under that version's names.
    #[test]
    fn the_engine_pin_names_a_release_and_every_file_doze_takes_from_it() {
        let mut lines = super::ENGINE_PIN.lines();
        let version = lines
            .next()
            .and_then(|l| l.strip_prefix("engine "))
            .unwrap_or_default();
        assert!(!version.is_empty(), "{}", super::ENGINE_PIN);
        let names: Vec<&str> = lines
            .filter_map(|l| l.split_once("  ").map(|(_, n)| n))
            .collect();
        for file in [
            format!("doze-containers-{version}-darwin-arm64.tar.gz"),
            format!("doze-containers-{version}-linux-x86_64.tar.gz"),
            format!("doze-containers-{version}-linux-arm64.tar.gz"),
            format!("doze-containers_{version}_amd64.deb"),
            format!("doze-containers_{version}_arm64.deb"),
            format!("doze-containers-{version}-1.x86_64.rpm"),
            format!("doze-containers-{version}-1.aarch64.rpm"),
        ] {
            assert!(names.contains(&file.as_str()), "the pin lists no {file}");
        }
    }
}
