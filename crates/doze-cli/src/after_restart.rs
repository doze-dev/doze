//! Projects come back by themselves after the computer restarted, or the person logged in again, all asleep: their
//! addresses answer, and nothing of them starts until somebody uses it.
//!
//! The login item ([`item`]) has the system run `doze __after-restart` at the next login. It goes through the projects of
//! this doze home one after another, starts the daemon of each that is due (`doze_projects::after_restart` has the
//! table), and ends; no process stays for it. A project's own lock says who may start it, so one that `doze up` or the
//! app is at is left to them.
//!
//! What cannot come back is left down with the reason in its record ([`judge`] looks before anything starts), which
//! `doze status`, `doze doctor` and the app show, and is tried again at the next login and not before.
//!
//! Nothing is said on a screen and nothing is asked: nobody may be there.

pub(crate) mod item;
mod judge;

use crate::cmd::up;
use crate::ctx::{Ctx, Terminals};
use crate::diag::Diagnostic;
use crate::output::Mode;
use crate::stack::Stack;
use doze_daemon::ctl::{RunDir, StackLock};
use doze_daemon::state_folder;
use doze_doctor::{Check, State};
use doze_order::Order;
use doze_projects::after_restart::Ended;
use doze_projects::at_login::{self, AtLogin};
use doze_projects::{Project, away, settings};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use time::OffsetDateTime;

pub(crate) use doze_os::after_restart::ARG;

/// With [`ARG`]: the surroundings are the person's already ([`crate::process`] asked their login shell).
pub(crate) const GO: &str = "--go";

/// How long the names service, which the system starts at the same time, is waited for. A project that starts before it
/// has its services on 127.0.0.1 until it starts again.
const NAMES_WITHIN: Duration = Duration::from_secs(20);

/// How long the login shell may take: a cold start of everything a person has in it, when the whole computer starts.
pub(crate) const SHELL_WITHIN: Duration = Duration::from_secs(10);

/// Writes down that the login item ran in the start `boot` of the computer, and why the login shell did not say its
/// environment (`shell`).
pub(crate) fn ran(home: &Path, boot: Option<&str>, shell: Option<String>) {
    let Some(boot) = boot.filter(|_| settings::after_restart(home) && home.is_dir()) else {
        return;
    };
    let exe = std::env::current_exe().unwrap_or_default();
    let now = AtLogin {
        boot: boot.to_owned(),
        program: exe.to_string_lossy().into_owned(),
        version: crate::ctx::VERSION.to_owned(),
        shell: shell.unwrap_or_default(),
    };
    if let Err(e) = at_login::save(home, &now) {
        eprintln!("doze: {}: {e}", home.display());
    }
}

/// Whether anything is to come back in the doze home `home`, in the start `boot` of the computer.
pub(crate) fn is_anything(home: &Path, boot: Option<&str>) -> bool {
    settings::after_restart(home) && !due(home, boot).is_empty()
}

/// The state folders of the projects that are due, the one used last at the end: it is at the top of the lists then, as it was.
fn due(home: &Path, boot: Option<&str>) -> Vec<PathBuf> {
    let mut all = doze_projects::list(home);
    all.retain(|p| is_due(p, boot));
    all.order_by_key(Project::last_used);
    all.iter().map(|p| p.dir().to_path_buf()).collect()
}

fn is_due(p: &Project, boot: Option<&str>) -> bool {
    p.is_due_back(boot, state_folder::ended(p.dir()))
}

/// `doze __after-restart`: brings back what is due.
pub(crate) fn run(ctx: &mut Ctx<'_>) {
    // Whatever this process was started with, nobody is asked.
    ctx.term = Terminals::default();
    let boot = ctx.host.boot_id();
    let Some(boot) = boot.filter(|_| settings::after_restart(&ctx.home)) else {
        return;
    };
    let due = due(&ctx.home, Some(&boot));
    if !due.is_empty() {
        wait_for_names(&ctx.home);
    }
    for dir in due {
        bring(ctx, &dir, &boot);
    }
}

/// Until names have addresses of their own again, where this computer is set up for that.
fn wait_for_names(home: &Path) {
    if doze_os::guard::kept_from_the_machine()
        || !doze_names::trust_store::domain_routed(doze_names::SUFFIX).0
    {
        return;
    }
    let net = doze_names::Registry::open(home, "doze").net();
    let from = Instant::now();
    while !doze_names::zone_usable(home, net) && from.elapsed() < NAMES_WITHIN {
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Brings the project of the state folder `dir` back, or writes down why not.
fn bring(ctx: &mut Ctx<'_>, dir: &Path, boot: &str) {
    // Somebody who has it starts it, or ends it.
    let Ok(Some(_lock)) = StackLock::try_take(&RunDir::of(dir)) else {
        return;
    };
    // Again, now that nobody else is at it.
    let Ok(Some(p)) = doze_projects::load(dir) else {
        return;
    };
    if !is_due(&p, Some(boot)) {
        return;
    }
    let came = start(ctx, &p);
    let now = OffsetDateTime::from(ctx.host.now());
    let written = doze_projects::update(dir, |p| match &came {
        Ok(()) => p.came_up(now, Some(boot.to_owned())),
        // It was said since the last login. Whoever deleted the folder is done with it.
        Err(why) if is_gone(p) && p.not_back() == Some(why.as_str()) => p.ended_by_person(),
        Err(why) => p.left_down(boot.to_owned(), why),
    });
    let said = match &came {
        Ok(()) => format!("{} is back, asleep", name(&p)),
        Err(why) => format!("{} was left down: {why}", name(&p)),
    };
    let _ = writeln!(ctx.err, "doze: {said}");
    if let Err(e) = written {
        let _ = writeln!(ctx.err, "doze: {}: {e}", dir.display());
    }
}

fn start(ctx: &mut Ctx<'_>, p: &Project) -> Result<(), String> {
    let config = PathBuf::from(&p.config);
    judge::is_there(ctx, &config)?;
    let mode = Mode {
        quiet: true,
        config: Some(config),
        ..Mode::fallback(ctx, false)
    };
    let stack = Stack::find(ctx, &mode).map_err(|d| said(&d))?;
    judge::may_start(ctx, &stack, p.dir())?;
    up::start_asleep(ctx, &mode, &stack).map_err(|d| said(&d))
}

/// The first line of a refusal: the rest is for who can act on it, and `doze up` says all of it again.
fn said(d: &Diagnostic) -> String {
    d.message.lines().next().unwrap_or_default().to_owned()
}

/// The project's name for a person: its stack's, else its folder's.
pub(crate) fn name(p: &Project) -> String {
    let folder = || {
        let dir = Path::new(&p.config).parent().and_then(Path::file_name);
        dir.unwrap_or_default().to_string_lossy().into_owned()
    };
    Some(p.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(folder)
}

fn folder(p: &Project) -> &Path {
    Path::new(&p.config).parent().unwrap_or(Path::new(""))
}

/// Its folder is deleted or moved, and not only away with its disk.
fn is_gone(p: &Project) -> bool {
    away::gone(&folder(p).to_string_lossy())
}

/// Why `p` was not looked at after a restart, though it ran: the login item did not run.
pub(crate) fn missed(ctx: &Ctx<'_>, p: &Project) -> Option<String> {
    let when = (ctx.host.boot_id(), state_folder::ended(p.dir()));
    at_login::missed(&ctx.home, p, (when.0.as_deref(), when.1), || item::all(ctx))
}

/// For `doze doctor`: each project that was to come back at the last login and did not, and what is missing from those that
/// did.
pub(crate) fn not_back(ctx: &Ctx<'_>) -> Vec<Check> {
    let check = |said| Check::new("after a restart", State::Warn, said);
    let mut out = Vec::new();
    let (mut names, mut item) = (Vec::new(), None);
    let mut shell = None;
    for p in doze_projects::list(&ctx.home) {
        shell = shell.or_else(|| without_shell(&ctx.home, p.dir()));
        if state_folder::ended(p.dir()) == Ended::Runs {
            continue;
        }
        if let Some(why) = missed(ctx, &p) {
            names.push(name(&p));
            item = Some(why);
        } else if let Some(why) = p.not_back() {
            let then = match is_gone(&p) {
                true => "if you moved it, doze up in its new place; if you deleted it, there is nothing to do: doze says this until the next login, and Remove in the app takes it off the list".to_owned(),
                false => format!("doze up in {} starts it", folder(&p).display()),
            };
            out.push(check(format!(
                "{} did not come back after the restart: {why} · {then}",
                name(&p)
            )));
        }
    }
    out.extend(item.map(|why| {
        check(format!(
            "{} did not come back after the restart: {why}",
            names.join(", ")
        ))
    }));
    out.extend(shell.map(|why| check(format!("projects {why}"))));
    out
}

/// That the project of the state folder `dir`, which came back after a restart and runs since, has not what the person's shell
/// sets.
pub(crate) fn without_shell(home: &Path, dir: &Path) -> Option<String> {
    let why = at_login::load(home).shell;
    (!why.is_empty() && runs_asleep(dir)).then(|| {
        format!(
            "came back after the restart without the environment of your shell: {why} · doze down && doze up in a terminal gives it that"
        )
    })
}

/// Whether the daemon of the state folder `dir` was started by the login item, and by nobody since.
pub(crate) fn runs_asleep(dir: &Path) -> bool {
    state_folder::identify(dir)
        .is_some_and(|pid| doze_daemon::came_back::is_asleep(&RunDir::of(dir), pid))
}

/// Forgets what ran before, in all projects that do not run now: they were not to come back while this was off, and do not
/// come back because it is on again.
pub(crate) fn from_now_on(home: &Path) {
    for p in doze_projects::list(home) {
        if state_folder::ended(p.dir()) != Ended::Runs {
            let _ = doze_projects::update(p.dir(), Project::ended_by_person);
        }
    }
}
