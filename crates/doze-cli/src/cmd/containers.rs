//! `doze containers …` (alias `cs`): one call into `doze-containers-cli`, the library `dzc` is built from, with
//! `Invocation::doze()` so every "fix:" and "Next:" line names `doze containers …`. The library prints its own
//! result and errors (the `doze/v2` contract, the published exit codes); what it asks of the machine goes through
//! this CLI's [`Host`], so a test's host answers for it too.

use crate::cli::EngineWord;
use crate::ctx::{Ctx, Host};
use crate::diag::{Diagnostic, ids};
use crate::machine;
use crate::output::{Done, Mode, Outcome};
use crate::shared;
use crate::stack::READ_TIMEOUT;
use crate::view::View;
#[cfg(unix)]
use doze_containers_cli::Signal;
use doze_containers_cli::args::Containers;
use doze_containers_cli::{
    Agreed, ClientInside, ClientRan, Code, Container, Globals, Invocation, Io, Problem, SharedAct,
    SharedContainer, StackAsker, StackRefused, StackVerb, Teller, Terminals, here, stack_of,
};
use doze_names::setup::{Plan, Shell};
use doze_order::Distinct;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The engine release this doze is pinned to: `engine X.Y.Z`, then that release's `SHA256SUMS` lines
/// (`tools/engine-pin.ts` writes it). `doze containers install` fetches that release on Linux, checked against these
/// sums, from doze-containers' own release (`engine/vX.Y.Z`), never doze's.
pub(crate) const ENGINE_PIN: &str = include_str!("../../../../packaging/containers-engine.pin");

/// How long the engine's download may take in all (it is tens of MB).
const DOWNLOAD: Duration = Duration::from_secs(600);

/// How long a stack's daemon may take to put one of its containers to sleep, wake it, or turn it off or on (the app's
/// verb timeout), without the time that an image is on its way.
const STACK_VERB: Duration = Duration::from_secs(30);

/// The help of `doze containers`: the whole command on one screen.
pub(crate) fn help() -> String {
    doze_containers_cli::help(&Invocation::doze())
}

/// `doze engine …`: an early word, never shipped. Exit 2 with the command it is now.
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

/// A wrong command line of `doze containers … -o json`, as the library says its own errors.
pub(crate) fn document(d: &Diagnostic) -> String {
    let mut p = Problem::new(doze_containers_cli::USAGE, d.message.clone());
    for note in &d.notes {
        p = p.note(note.clone());
    }
    doze_containers_cli::error_document(&match &d.fix {
        Some(fix) => p.fix(fix.clone()),
        None => p,
    })
}

/// What the library asks of the machine, answered by this CLI's host.
struct Machine<'a> {
    host: &'a dyn Host,
    /// The doze home, where the running stacks' control sockets are; `None`: no stack is reached, as `dzc` itself
    /// reaches none.
    home: Option<PathBuf>,
    /// The privileged step asks with the system's prompt (the app set it) instead of sudo.
    prompt: bool,
}

impl doze_containers_cli::Host for Machine<'_> {
    fn var(&self, name: &str) -> Option<String> {
        self.host.var(name)
    }
    fn person_home(&self) -> Option<PathBuf> {
        self.host.person_home()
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
        Box::new(move || interrupt.take())
    }
    #[cfg(unix)]
    fn signals(&self) -> Box<dyn Fn() -> Option<Signal>> {
        match self.host.hands_terminal() {
            true => doze_containers_cli::signals(),
            false => doze_containers_cli::ctrl_c_alone(self.interrupt()),
        }
    }
    fn reader_gone(&self) -> bool {
        self.host.reader_gone()
    }
    fn privileged(&self, what: &str, script: &str) -> Result<(), Problem> {
        let plan = Plan::root(what, Shell::Sh, script);
        self.host
            .privileged(&plan, self.prompt)
            .map_err(|r| problem_of(machine::refused(&r, &plan)))
    }
    fn shared(&self) -> Result<Vec<SharedContainer>, Problem> {
        match &self.home {
            Some(home) => shared::all(home).map_err(problem_of),
            None => Ok(Vec::new()),
        }
    }
    fn shared_reset(&self, name: &str) -> Result<doze_display::Reset, Problem> {
        match &self.home {
            Some(home) => {
                shared::reset_plan(home, self.host.daemon_exe(), name).map_err(problem_of)
            }
            None => Err(doze_containers_cli::unreached(name, SharedAct::Reset)),
        }
    }
    fn shared_act(&self, name: &str, act: SharedAct, agreed: &Agreed) -> Result<String, Problem> {
        match &self.home {
            Some(home) => {
                shared::act(home, self.host.daemon_exe(), name, (act, agreed)).map_err(problem_of)
            }
            None => Err(doze_containers_cli::unreached(name, act)),
        }
    }
    fn cuts_first_start(&self, stack: &str, block: &str) -> Option<String> {
        let home = self.home.as_deref()?;
        cuts_first_start(home, stack, block).then(|| doze_daemon::container::cut_said(block))
    }
    fn teller(&self) -> Teller {
        let home = self.home.clone();
        std::sync::Arc::new(move |all| {
            if let Some(home) = &home {
                tell(home, all);
            }
        })
    }
    fn stack_verb(&self, stack: &str, block: &str, verb: StackVerb) -> Result<(), StackRefused> {
        match &self.home {
            Some(home) => stack_verb(home, self.host.daemon_exe(), stack, block, verb),
            None => Err(StackRefused::Unreached),
        }
    }
    fn stack_asker(&self) -> StackAsker {
        let (home, exe) = (self.home.clone(), self.host.daemon_exe());
        std::sync::Arc::new(move |stack, block, verb| match &home {
            Some(home) => stack_verb(home, exe.clone(), stack, block, verb),
            None => Err(StackRefused::Unreached),
        })
    }
    fn stack_follows_engine(&self, stack: &str, block: &str) -> bool {
        self.home
            .as_deref()
            .is_none_or(|home| stack_follows_engine(home, stack, block))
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
            .then(doze_os::terminal::size)
            .flatten()
    }
}

/// The library's machine for a step of doze's own: it asks no stack anything.
fn own_steps<'a>(ctx: &Ctx<'a>) -> Machine<'a> {
    Machine {
        host: ctx.host,
        home: None,
        prompt: machine::prompt(ctx),
    }
}

/// What of the container engine is here, for `doze uninstall`.
pub(crate) fn leaving(ctx: &Ctx<'_>, delete_data: bool) -> doze_containers_cli::leaving::Here {
    let projects = doze_projects::list(&ctx.home).into_iter().map(|p| p.name);
    let shared = doze_projects::shared::key(&ctx.home).dir().is_dir();
    let own: Vec<String> = projects
        .filter(|name| !name.is_empty())
        .chain(shared.then(|| doze_projects::shared::NAME.to_owned()))
        .collect();
    let data = delete_data.then_some(own.as_slice());
    doze_containers_cli::leaving::look(&own_steps(ctx), &ctx.home, crate::ctx::VERSION, data)
}

/// Takes the engine off a Mac, for `doze uninstall`.
pub(crate) fn take_off(ctx: &Ctx<'_>) -> Result<(), Problem> {
    doze_containers_cli::leaving::take_off(&own_steps(ctx), &ctx.home, crate::ctx::VERSION)
}

/// A doze diagnostic as the library's problem: its code, words and fix.
fn problem_of(d: Diagnostic) -> Problem {
    Problem {
        code: Code::of(d.id.code, d.id.exit.code(), d.id.exit.kind()),
        message: d.message,
        notes: d.notes,
        fix: d.fix,
        plain: false,
    }
}

/// Whether a stop of `block` of the running stack `stack` cuts its first start, as its daemon says; one that does not
/// answer says nothing.
fn cuts_first_start(home: &Path, stack: &str, block: &str) -> bool {
    use crate::cmd::first_start_waits::is_cut_by_a_stop;
    if stack == doze_projects::shared::NAME {
        let conn = shared::open(home, STACK_VERB).ok().flatten();
        return conn.is_some_and(|c| c.snapshot().is_ok_and(|s| is_cut_by_a_stop(&c, &s, block)));
    }
    doze_projects::running(home).into_iter().any(|r| {
        let client = doze_control::Client::socket(r.socket)
            .named("cli")
            .with_timeout(Some(STACK_VERB));
        client.dial().is_ok_and(|c| {
            let said = c.snapshot().ok().filter(|s| s.stack == stack);
            said.is_some_and(|s| is_cut_by_a_stop(&c, &s, block))
        })
    })
}

/// Asks the running stack named `stack` (the name its daemon gives) to sleep, wake, turn off or turn on its block
/// `block`, as `doze sleep <block>` (`wake`, `off`, `on`) in its folder does; a daemon that does not answer is passed over. `Down`: doze runs no stack
/// by that name.
fn stack_verb(
    home: &Path,
    exe: Option<PathBuf>,
    stack: &str,
    block: &str,
    verb: StackVerb,
) -> Result<(), StackRefused> {
    if stack == doze_projects::shared::NAME {
        // No project's stack has the name.
        let done = shared::verb(home, exe, block, verb);
        return done.map_err(|d| StackRefused::Said(problem_of(d)));
    }
    let verb = match verb {
        StackVerb::Sleep => doze_control::Verb::Sleep,
        StackVerb::Wake => doze_control::Verb::Wake,
        StackVerb::Off => doze_control::Verb::Off,
        StackVerb::On => doze_control::Verb::On,
    };
    for r in doze_projects::running(home) {
        let client = doze_control::Client::socket(r.socket)
            .named("cli")
            .with_timeout(Some(STACK_VERB));
        let Ok(conn) = client.dial() else {
            continue;
        };
        if conn.snapshot().is_ok_and(|s| s.stack == stack) {
            let ask = crate::cmd::ask::Asker::within(conn, home, STACK_VERB);
            return ask.verb_done(verb, block).map_err(|e| {
                StackRefused::Said(problem_of(crate::stack::daemon_error(&e, Some(block))))
            });
        }
    }
    Err(StackRefused::Down)
}

/// Fills in, for each container of a stack among `all`, what the daemon that runs the stack says of it. A daemon that
/// does not answer says nothing.
fn tell(home: &Path, all: &mut [Container]) {
    let of = |c: &Container| stack_of(c).map(|(stack, _)| stack);
    let stacks: BTreeSet<String> = all.iter().filter_map(of).distinct();
    if stacks.contains(doze_projects::shared::NAME) {
        shared::tell(home, all);
    }
    if stacks.iter().all(|s| s == doze_projects::shared::NAME) {
        return;
    }
    for r in doze_projects::running(home) {
        let client = doze_control::Client::socket(r.socket)
            .named("cli")
            .with_timeout(Some(READ_TIMEOUT));
        let Ok(said) = client.dial().and_then(|c| c.snapshot()) else {
            continue;
        };
        for c in all.iter_mut() {
            let Some((_, block)) = stack_of(c).filter(|(s, _)| *s == said.stack) else {
                continue;
            };
            let v = said.instances.iter().find(|v| v.name == block);
            if let Some(v) = v.filter(|v| v.shared.is_empty()) {
                c.told.port = here(&v.address);
            }
        }
    }
}

/// Whether the running stack named `stack` says its container block `block`'s phase in the engine: a daemon from
/// before doze followed the engine says none. `true` when no daemon answers (nothing to tell).
fn stack_follows_engine(home: &Path, stack: &str, block: &str) -> bool {
    for r in doze_projects::running(home) {
        let client = doze_control::Client::socket(r.socket)
            .named("cli")
            .with_timeout(Some(STACK_VERB));
        let Ok(conn) = client.dial() else {
            continue;
        };
        match conn.snapshot() {
            Ok(s) if s.stack == stack => {
                return !s
                    .instances
                    .iter()
                    .any(|i| i.name == block && i.kind == "container" && i.container.is_empty());
            }
            _ => {}
        }
    }
    true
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
pub(crate) fn dzc(argv: Vec<std::ffi::OsString>, ctx: &mut Ctx<'_>, stacks: bool) -> u8 {
    let machine = Machine {
        host: ctx.host,
        home: stacks.then(|| ctx.home.clone()),
        prompt: machine::prompt(ctx),
    };
    doze_containers_cli::main(argv, &Invocation::dzc(), &mut io(ctx, &machine))
}

/// Whether the containers engine answers, for `doze doctor` of a project that has a container.
#[cfg(unix)]
pub(crate) fn engine_answers(ctx: &Ctx<'_>) -> Result<(), Problem> {
    doze_containers_cli::engine_answers(&own_steps(ctx), &ctx.home, crate::ctx::VERSION)
}

/// Runs the command in the library. It has printed everything by the time it returns; what is left is its exit code.
pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, c: &Containers) -> Done {
    let machine = Machine {
        host: ctx.host,
        home: Some(ctx.home.clone()),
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

/// Runs a database's own client in its container, on this terminal. `found` is told which program, before it has the
/// terminal.
pub(crate) fn client_inside(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    what: &ClientInside<'_>,
    found: &mut dyn FnMut(&mut Io<'_>, &str),
) -> Result<ClientRan, Diagnostic> {
    let machine = Machine {
        host: ctx.host,
        home: Some(ctx.home.clone()),
        prompt: machine::prompt(ctx),
    };
    let globals = Globals {
        yes: mode.yes,
        quiet: mode.quiet,
        no_color: mode.no_color,
    };
    let mut io = io(ctx, &machine);
    doze_containers_cli::client_inside(what, &globals, &Invocation::doze(), &mut io, found)
        .map_err(diagnostic_of)
}

/// The library's problem as a doze diagnostic, with its exit code.
fn diagnostic_of(p: Problem) -> Diagnostic {
    let id = ids::Id {
        code: p.code.id,
        exit: crate::exit::Exit::Child(p.code.exit),
    };
    let mut d = Diagnostic::new(id, p.message);
    d.notes = p.notes;
    d.fix = p.fix;
    d
}

#[cfg(test)]
mod tests {
    /// A stack's container's sleep goes to the daemon whose stack has that name, as `doze sleep <block>` sends it
    /// there; with no stack of that name running, nothing is sent and it is Down.
    #[cfg(unix)]
    #[test]
    fn a_stack_verb_goes_to_the_daemon_of_the_stack_named_and_only_there() {
        use doze_containers_cli::{StackRefused, StackVerb};
        use doze_control::fixture::{FixtureDaemon, Script};
        let home = std::env::temp_dir().join(format!("dz-stv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        assert_eq!(
            super::stack_verb(&home, None, "post", "mail", StackVerb::Sleep),
            Err(StackRefused::Down),
            "no stack runs"
        );
        let start = |slug: &str, stack: &str| {
            let key = doze_projects::StackKey::new(home.join("projects").join(slug));
            std::fs::create_dir_all(key.run_dir()).unwrap();
            let text = format!(r#"{{"status":{{"ok":true,"stack":"{stack}"}}}}"#);
            FixtureDaemon::start(&key.socket(), Script::parse(slug, &text).unwrap()).unwrap()
        };
        let (shop, post) = (start("a", "shop"), start("b", "post"));
        let verbs = |d: &FixtureDaemon| -> Vec<(String, String)> {
            d.requests()
                .into_iter()
                .filter(|r| !r.op.is_empty() && r.op != "status")
                .map(|r| (r.op, r.db))
                .collect()
        };
        assert_eq!(
            super::stack_verb(&home, None, "post", "mail", StackVerb::Sleep),
            Ok(())
        );
        assert_eq!(
            super::stack_verb(&home, None, "post", "mail", StackVerb::Wake),
            Ok(())
        );
        for verb in [StackVerb::Off, StackVerb::On] {
            assert_eq!(super::stack_verb(&home, None, "post", "mail", verb), Ok(()));
        }
        assert_eq!(
            verbs(&post),
            [
                ("sleep".to_owned(), "mail".to_owned()),
                ("wake".to_owned(), "mail".to_owned()),
                ("off".to_owned(), "mail".to_owned()),
                ("on".to_owned(), "mail".to_owned())
            ]
        );
        assert!(verbs(&shop).is_empty(), "another stack was asked");
        assert_eq!(
            super::stack_verb(&home, None, "market", "search", StackVerb::Sleep),
            Err(StackRefused::Down)
        );
        shop.stop();
        post.stop();
        let _ = std::fs::remove_dir_all(&home);
    }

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
