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
use doze_projects::{Project, settings};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use time::OffsetDateTime;

pub(crate) use doze_os::after_restart::ARG;

/// With [`ARG`]: the surroundings are the person's already ([`crate::process`] asked their login shell).
pub(crate) const GO: &str = "--go";

/// How long the names service, which the system starts at the same time, is waited for. A project that starts before it
/// has its services on 127.0.0.1 until it starts again.
const NAMES_WITHIN: Duration = Duration::from_secs(20);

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

/// For `doze doctor`: each project that was to come back at the last login and did not.
pub(crate) fn not_back(home: &Path) -> Vec<Check> {
    let all = doze_projects::list(home).into_iter();
    all.filter(|p| state_folder::ended(p.dir()) != Ended::Runs)
        .filter_map(|p| {
            let said = format!(
                "{} did not come back after the restart: {} · doze up in {} starts it",
                name(&p),
                p.not_back()?,
                Path::new(&p.config)
                    .parent()
                    .unwrap_or(Path::new(""))
                    .display()
            );
            Some(Check::new("after a restart", State::Warn, said))
        })
        .collect()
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
