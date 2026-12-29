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

use crate::cmd::{folder_away, up};
use crate::ctx::{Ctx, Terminals};
use crate::diag::Diagnostic;
use crate::output::Mode;
use crate::stack::Stack;
use doze_daemon::ctl::{RunDir, StackLock};
use doze_daemon::state_folder;
use doze_doctor::{Check, State};
use doze_order::Order;
use doze_os::shell_env::Whole;
use doze_projects::after_restart::Ended;
use doze_projects::at_login::{self, AtLogin};
use doze_projects::{Project, away, settings};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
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

/// The first run of the login item: writes down that it ran, and has a second one, in the environment of the person's login
/// shell, bring back what is due. Whatever keeps that from being is written down too, and said.
pub(crate) fn begin(
    home: &Path,
    boot: Option<&str>,
    theirs: impl FnOnce() -> Whole,
    second: &dyn Fn(&BTreeMap<String, String>) -> io::Result<ExitStatus>,
) {
    let due = is_anything(home, boot);
    let mut now = AtLogin::default();
    ran(home, boot, &now);
    if !due {
        return;
    }
    let theirs = theirs();
    now.shell = theirs.why.clone().unwrap_or_default();
    let mut ended = second(&theirs.vars);
    if let Err(e) = &ended {
        // More than the system lets a program have, most likely: the projects are worth more than the variables.
        now.shell = format!("a program could not be started with it: {e}");
        let path = theirs.vars.get_key_value("PATH");
        ended = second(
            &path
                .map(|(k, v)| (k.clone(), v.clone()))
                .into_iter()
                .collect(),
        );
    }
    now.failed = match ended {
        Ok(how) if how.success() => String::new(),
        Ok(how) => format!("it ended early ({how})"),
        Err(e) => format!("it could not start itself: {e}"),
    };
    if now != AtLogin::default() {
        ran(home, boot, &now);
    }
}

/// Writes down that the login item ran in the start `boot` of the computer, and what `went` wrong.
fn ran(home: &Path, boot: Option<&str>, went: &AtLogin) {
    let Some(boot) = boot.filter(|_| settings::after_restart(home) && home.is_dir()) else {
        return;
    };
    let exe = std::env::current_exe().unwrap_or_default();
    let now = AtLogin {
        boot: boot.to_owned(),
        program: exe.to_string_lossy().into_owned(),
        version: crate::ctx::VERSION.to_owned(),
        ..went.clone()
    };
    if let Err(e) = at_login::save(home, &now) {
        eprintln!("doze: {}: {e}", home.display());
    }
}

/// Whether anything is to come back in the doze home `home`, in the start `boot` of the computer.
fn is_anything(home: &Path, boot: Option<&str>) -> bool {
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
        // Again at the next login, and at each until a person says otherwise: a folder that is gone may come back.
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
    // As it was started: a folder that was read whole is read whole again.
    let starts = p.starts_with();
    judge::is_there(ctx, Path::new(&p.config), &starts)?;
    let mode = Mode {
        quiet: true,
        config: Some(starts),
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
    let folder = folder(p).to_string_lossy().into_owned();
    folder_away::within(move || away::gone(&folder)).unwrap_or(false)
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
                true => format!(
                    "doze up in its new place, or if you deleted it: doze down -c {}",
                    word(&p.config)
                ),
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

/// `path` as one word of a shell.
fn word(path: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-+@:\\".contains(c);
    match path.chars().all(plain) {
        true => path.to_owned(),
        false => crate::cmd::env::quote(path),
    }
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::cell::RefCell;
    use std::os::unix::process::ExitStatusExt as _;

    /// A doze home with a project that ran before the restart, and how the second run goes with so many variables.
    fn after(tag: &str, second: &dyn Fn(usize) -> io::Result<ExitStatus>) -> (AtLogin, Vec<usize>) {
        let home = std::env::temp_dir().join(format!("dz-begin-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        doze_projects::update(&home.join("projects/shop"), |p| {
            p.came_up(OffsetDateTime::now_utc(), Some("b-1".into()));
        })
        .unwrap();
        let theirs = || Whole {
            vars: [("PATH", "/bin"), ("KEY", "canary")]
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .into(),
            why: None,
        };
        let asked = RefCell::new(Vec::new());
        begin(&home, Some("b-2"), theirs, &|vars| {
            asked.borrow_mut().push(vars.len());
            second(vars.len())
        });
        let text = std::fs::read_to_string(home.join(at_login::FILE)).unwrap();
        assert!(!text.contains("canary"), "{text}");
        let last = at_login::load(&home);
        std::fs::remove_dir_all(&home).unwrap();
        (last, asked.into_inner())
    }

    #[test]
    fn a_second_run_that_cannot_be_is_written_down() {
        let full = || io::Error::other("Argument list too long");
        let (last, asked) = after("fine", &|_| Ok(ExitStatus::from_raw(0)));
        assert_eq!((last.failed.as_str(), last.shell.as_str()), ("", ""));
        assert_eq!((last.boot.as_str(), asked), ("b-2", vec![2]));
        // Without the variables it goes on, and says that they are missing.
        let (last, asked) = after("much", &|n| match n {
            1 => Ok(ExitStatus::from_raw(0)),
            _ => Err(full()),
        });
        assert_eq!((last.failed.as_str(), asked), ("", vec![2, 1]));
        assert!(last.shell.contains("Argument list too long"), "{last:?}");
        let (last, _) = after("never", &|_| Err(full()));
        assert!(last.failed.contains("Argument list too long"), "{last:?}");
        let (last, _) = after("killed", &|_| Ok(ExitStatus::from_raw(9)));
        assert!(last.failed.contains("ended early"), "{last:?}");
    }
}
