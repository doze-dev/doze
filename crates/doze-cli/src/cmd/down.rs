//! `doze down` (Go cmd/doze/down.go and internal/daemonctl `Stop`): the daemon is asked to stop with SIGTERM to the
//! exact pid its pid file names, and its own shutdown puts every service to sleep. Better than Go:
//! - the pid is signalled only when it is the daemon: the process that holds the stack's daemon lock, by the pid and
//!   the identity mark it wrote there, leading its own group (the daemon is started in a session of its own). Go
//!   signalled whatever held the pid file's pid, so a stale file could stop a stranger;
//! - a daemon that holds the lock is never reported as "not running": one still starting (no pid file yet) is said
//!   and stopped, and one that cannot be proven is refused;
//! - after the stop, nothing is left: a leftover socket or pid file is removed and said;
//! - a socket that answers with no daemon pid behind it is refused, not reported as "not running" (Go's `Pid()` was 0
//!   and it said exit 0 while the daemon kept running).
//!
//! The run and `--dry-run` share one decision ([`decide`]), so the plan says exactly what the run would do.
//! The result is Go's: `{"stopped": true}` and "✓ doze stopped", or `{"stopped": false}` and "doze is not running";
//! `cleared` (the leftovers removed) is added. What was awake is remembered for the next `up` first (Go's
//! `rememberDown`, [`crate::cmd::remember`]).

use crate::cli::args::Down;
use crate::cmd::backup::listed;
use crate::cmd::remember::By;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::notice::Notices;
use crate::output::{Done, Mode, Outcome};
use crate::paint::Paint;
use crate::plan::{Op, Plan};
use crate::stack::Stack;
use crate::view::View;
use doze_config::Config;
use doze_daemon::left_running::{self, NotStopped};
use doze_daemon::stopping;
use doze_projects::StackKey;
use serde::Serialize;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Past the daemon's whole stop. Go waited 20 s, which a stack two needs deep with a slow stopper at each level can pass: `down` would report a
/// failure and let go of the stack lock while the daemon was still stopping, and an `up` would race it.
const STOP_WAIT: Duration = doze_daemon::state_folder::STOP_WAIT;
const POLL: Duration = Duration::from_millis(100);
/// How often it says what it still waits for.
const SAY_EVERY: Duration = Duration::from_secs(5);
/// The daemon writes its pid file just after its socket accepts; a `down` in that instant waits this long for it.
const PID_WAIT: Duration = Duration::from_secs(2);

/// What `down` did.
#[derive(Debug, Serialize)]
pub struct Stopped {
    /// False: nothing of it ran.
    pub stopped: bool,
    /// No daemon ran: this ended what one that is gone had left.
    #[serde(skip)]
    pub left: bool,
    /// Leftovers removed (a socket, a pid file). Not in Go's result; left out when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cleared: Vec<String>,
    /// The containers this project shares with others, which were left as they are; left out when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shared: Vec<String>,
}

impl Stopped {
    pub(crate) fn human(&self, p: Paint) -> String {
        let mut out = String::new();
        for c in &self.cleared {
            out.push_str(&format!("{}\n", p.dim(&format!("removed a leftover {c}"))));
        }
        if self.stopped {
            let what = match self.left {
                true => "stopped what doze had left running",
                false => "doze stopped",
            };
            out.push_str(&format!("{} {what}\n", p.ok("✓")));
            if let Some(left) = crate::shared::left(&self.shared) {
                out.push_str(&format!("  {}\n", p.dim(&left)));
            }
        } else {
            out.push_str(&format!("{}\n", p.dim("doze is not running")));
        }
        out
    }
}

/// What `down` finds.
enum Found {
    /// The daemon, by its pid.
    Daemon(u32),
    /// A socket that answers, with no daemon pid behind it: refused.
    Unknown,
    /// The daemon lock is held, by nothing proven to be a daemon doze started (its words say who): refused.
    Held(String),
    /// Nothing running; these files are what a daemon that is gone left.
    Gone(Vec<(PathBuf, &'static str)>),
}

/// The stack, also when its folder or its doze.hcl is gone. A dry run looks as every command does, and goes by the record
/// only when that finds nothing.
fn find(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    a: &Down,
) -> Result<(Stack, Option<crate::cmd::old_name::Stays>), Diagnostic> {
    match a.dry.dry_run {
        true => Stack::find_to_change(ctx, mode, &a.dry)
            .or_else(|_| super::folder_away::find(ctx, mode)),
        false => super::folder_away::find(ctx, mode),
    }
}

/// `doze down [--now] [--dry-run]`.
pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Down, notices: &mut Notices) -> Outcome {
    let (stack, stays) = find(ctx, mode, a)?;
    if let Some(stays) = stays {
        stays.say(ctx);
    }
    // Before the lock: the `down` that waits for it has that, and this one may be there to cut it short.
    let ended = match a.dry.dry_run {
        true => false,
        false => stopping_already(ctx, &stack, a.now)?,
    };
    // Under the stack lock `up` and `run` take, so a stop never races a start or a boot. A stack that never
    // ran gets its run folder for the lock.
    let _lock = if a.dry.dry_run {
        None
    } else {
        Some(crate::stack::lock(ctx, &stack)?)
    };
    let found = decide(&stack)?;
    if a.dry.dry_run {
        return Ok(Done::ok(View::Plan(plan(
            &ctx.home,
            &stack,
            (&found, a.now),
            notices,
        )?)));
    }
    let by = match a.for_shutdown {
        true => By::Shutdown,
        false => By::Person,
    };
    let cfg = match found {
        Found::Unknown | Found::Held(_) => None,
        // Whoever ended it before the shutdown came has said so.
        Found::Gone(_) if by == By::Shutdown => stack.loader.shape(&stack.project).ok(),
        Found::Gone(_) | Found::Daemon(_) => remember(ctx, notices, &stack, by),
    };
    let mut left = false;
    let stopped = match found {
        Found::Unknown => return Err(unknown()),
        Found::Held(who) => return Err(held(&who)),
        Found::Gone(_) => {
            left = end_left(ctx, notices, &stack, cfg.as_ref())?;
            ended || left
        }
        Found::Daemon(pid) => {
            if doze_projects::daemon_pid(&stack.key).is_none_or(|p| p.pid != pid) {
                notices.add(format!(
                    "a doze daemon (pid {pid}) is starting for this stack; it is asked to stop"
                ));
            }
            if a.now {
                now(ctx, &stack, pid, &awake_now(&stack))?;
            }
            stop(&stack.key, pid, &mut on(ctx))?
        }
    };
    if let Some(cfg) = &cfg {
        let project = crate::cmd::backup::folder_of(cfg);
        // It holds on to its data without a daemon too, and nothing says so any more.
        if let Some(who) = doze_backup::note::busy(&ctx.home, |n| n.project == project) {
            notices.add(who);
        }
    }
    let cleared = clear(&leftovers(&stack.key));
    if let Some(cfg) = &cfg {
        let_go(ctx, notices, &stack, cfg);
    }
    Ok(Done::ok(View::Stopped(Stopped {
        stopped,
        left: left && !ended,
        cleared,
        shared: cfg.as_ref().map(shared).unwrap_or_default(),
    })))
}

/// Ends what a daemon that was killed left running, which nothing else would ever stop; whether there was anything. What is
/// being waited for is said as it goes: a database may take its whole grace to write what it holds.
fn end_left(
    ctx: &mut Ctx<'_>,
    notices: &mut Notices,
    stack: &Stack,
    cfg: Option<&Config>,
) -> Result<bool, Diagnostic> {
    if cfg.is_none() && left_running::may_have_containers(&ctx.home) {
        notices.add(NOT_LOOKED_AT);
    }
    match left_running::stop(stack.key.dir(), cfg, &mut on(ctx)) {
        Ok(done) => {
            done.said.into_iter().for_each(|said| notices.add(said));
            Ok(done.ended)
        }
        // A daemon took the stack's lock since the look: the socket and the pid file are its own, and stay.
        Err(NotStopped::Held(why)) => Err(held(&why)),
        Err(NotStopped::Containers { why, done }) => {
            let d = Diagnostic::new(
                ids::DAEMON_REFUSED,
                format!("a container of this stack still runs, or may: {why}"),
            );
            let d = done.said.into_iter().fold(d, Diagnostic::note);
            Err(d.fix("doze down tries again"))
        }
    }
}

/// Tells doze's daemon for shared containers which of them this project uses no more. One that cannot be told now is told
/// by the next `up` or `down`.
fn let_go(ctx: &Ctx<'_>, notices: &mut Notices, stack: &Stack, cfg: &Config) {
    let owed = doze_daemon::share::owed_goodbye(stack.key.dir(), cfg);
    let Some(exe) = ctx.host.daemon_exe().filter(|_| !owed.is_empty()) else {
        return;
    };
    let there = (ctx.home.as_path(), exe, crate::ctx::VERSION);
    if let Err(why) = doze_daemon::share::say_goodbye(stack.key.dir(), cfg, there) {
        notices.add(format!(
            "{} counts as used by this project until its next up or down: {why}",
            owed.join(", ")
        ));
    }
}

/// The shared containers of `cfg`, by their names.
fn shared(cfg: &Config) -> Vec<String> {
    let shared = cfg.instances.iter().filter_map(|i| i.shared());
    crate::stack::unique(&shared.map(|s| s.name.clone()).collect::<Vec<_>>())
}

fn decide(stack: &Stack) -> Result<Found, Diagnostic> {
    if let Some(pid) = identify(&stack.key) {
        return Ok(Found::Daemon(pid));
    }
    if stack.read()?.is_some() {
        // A daemon of an older doze answers a moment before its pid file is written; a pid file that names
        // another process is not waited for. A file that exists but names nothing yet is one being written.
        let waited = Instant::now();
        while waited.elapsed() < PID_WAIT && doze_projects::daemon_pid(&stack.key).is_none() {
            std::thread::sleep(POLL);
            if let Some(pid) = identify(&stack.key) {
                return Ok(Found::Daemon(pid));
            }
        }
        return Ok(identify(&stack.key).map_or(Found::Unknown, Found::Daemon));
    }
    // Nothing answers. A held lock still means a daemon: "not running" is said only when nobody holds it.
    use doze_daemon::LockHolder as Holder;
    Ok(match doze_daemon::lock_holder(stack.key.dir()) {
        Holder::Nobody => Found::Gone(leftovers(&stack.key)),
        Holder::Named { pid, .. } => {
            Found::Held(format!("pid {pid} holds the stack's daemon lock"))
        }
        Holder::Unnamed => Found::Held(
            "a process that does not say who it is holds the stack's daemon lock".into(),
        ),
        Holder::Unknown => Found::Held(
            "the stack's daemon lock could not be read, or another doze down holds it".into(),
        ),
    })
}

/// The daemon's pid, if a daemon can be proven ([`doze_daemon::state_folder::identify`]).
pub(crate) fn identify(key: &StackKey) -> Option<u32> {
    doze_daemon::state_folder::identify(key.dir())
}

pub(crate) fn leftovers(key: &StackKey) -> Vec<(PathBuf, &'static str)> {
    [
        (key.socket(), "control socket"),
        (key.pid_file(), "pid file"),
    ]
    .into_iter()
    .filter(|(p, _)| p.exists())
    .collect()
}

fn held(who: &str) -> Diagnostic {
    Diagnostic::new(
        ids::DAEMON_REFUSED,
        format!(
            "a doze daemon is starting or running for this stack, and nothing was stopped or removed: {who}, and it could not be proven to be a daemon doze started"
        ),
    )
    .fix("run doze down again in a moment; if it says the same, doze bug writes a report with the daemon's log")
}

fn unknown() -> Diagnostic {
    Diagnostic::new(
        ids::DAEMON_REFUSED,
        "a doze daemon answers for this stack, but its pid file (run/doze.pid in the stack's state folder) names no process doze started",
    )
    .fix("doze bug writes a report with the daemon's log")
}

/// What was awake, remembered first so the next `up` can offer it (Go `rememberDown`). A config that does not load
/// does not keep the stack from stopping (Go exited 5 and left running the stack the user asked to stop): a warning
/// names the config's error, and only that it went down is remembered. What doze.hcl says, when it loads.
fn remember(ctx: &Ctx<'_>, notices: &mut Notices, stack: &Stack, by: By) -> Option<Config> {
    let cfg = match stack.loader.shape(&stack.project) {
        Ok(cfg) => cfg,
        Err(d) => {
            notices.add(format!(
                "doze.hcl does not load ({}); down goes on, and what was awake is not remembered for the next up",
                d.message
            ));
            crate::cmd::remember::remember_down_alone(ctx, notices, stack.key.dir(), by);
            return None;
        }
    };
    let snap = stack.read().ok().flatten().and_then(|c| c.snapshot().ok());
    let dir = crate::cmd::remember::record_dir(&cfg, stack.key.dir());
    crate::cmd::remember::remember_down(ctx, notices, (&cfg, &dir), snap.as_ref(), by);
    Some(cfg)
}

/// What is said when doze.hcl does not load and a containers engine runs.
const NOT_LOOKED_AT: &str = "its containers were not looked at, for doze.hcl, which names them, does not load; doze containers ps shows what is up";

/// What `--now` costs, of each.
const CUT_SHORT: &str =
    "it has 2 s to stop and is then killed: what it had not saved yet may be lost";

/// Lines for the person who waits.
pub(crate) fn on<'a>(ctx: &'a mut Ctx<'_>) -> impl FnMut(String) + 'a {
    let err = &mut *ctx.err;
    move |line| {
        let _ = writeln!(err, "{line}");
    }
}

/// Waits for a daemon that is stopping already, and says so; whether there was one. It is not asked again: only `--now`
/// cuts short what it does.
fn stopping_already(ctx: &mut Ctx<'_>, stack: &Stack, now_too: bool) -> Result<bool, Diagnostic> {
    let dir = stack.key.dir();
    let Some(pid) = identify(&stack.key).filter(|pid| stopping::is_asked(dir, *pid)) else {
        return Ok(false);
    };
    let said = stopping::waits_for(dir, pid);
    let what = match said.as_deref() {
        // It does not say yet, or is of an older doze.
        None => "what it runs".to_owned(),
        Some([]) => "its last part".to_owned(),
        Some(names) => listed(names),
    };
    let _ = writeln!(ctx.err, "doze is stopping already; waiting for {what}");
    if now_too {
        now(ctx, stack, pid, &said.unwrap_or_default())?;
    }
    wait(&stack.key, pid, STOP_WAIT, &mut on(ctx))?;
    Ok(true)
}

/// What is awake, for a daemon that answers.
fn awake_now(stack: &Stack) -> Vec<String> {
    let snap = stack.read().ok().flatten().and_then(|c| c.snapshot().ok());
    let all = snap.map(|s| s.instances).unwrap_or_default();
    let awake = all
        .into_iter()
        .filter(|v| crate::cmd::status::awake(&v.state));
    awake.map(|v| v.name).collect()
}

/// Tells the daemon `pid` to cut its stop short, and the person what that is: `names`.
fn now(ctx: &mut Ctx<'_>, stack: &Stack, pid: u32, names: &[String]) -> Result<(), Diagnostic> {
    for name in names {
        let _ = writeln!(ctx.err, "{name}: {CUT_SHORT}");
    }
    if let Err(e) = stopping::hurry(stack.key.dir(), pid) {
        let what = format!("the doze daemon (pid {pid}) could not be told to stop now: {e}");
        return Err(Diagnostic::new(ids::DAEMON_REFUSED, what).fix("doze down waits for it"));
    }
    Ok(())
}

/// SIGTERM to exactly `pid`, the daemon of `key`, then wait for it to go. False: the pid was not ours to signal after all
/// (another user's, since the check), so nothing was stopped.
pub(crate) fn stop(
    key: &StackKey,
    pid: u32,
    say: &mut dyn FnMut(String),
) -> Result<bool, Diagnostic> {
    if let Err(err) = stopping::ask(key.dir(), pid) {
        return match err.kind() {
            std::io::ErrorKind::Unsupported => Err(Diagnostic::new(
                ids::NOT_BUILT,
                "`doze down` cannot stop the daemon on Windows yet",
            )
            .fix("run it on macOS or Linux for now")),
            std::io::ErrorKind::PermissionDenied => Ok(false),
            _ if !doze_os::process::alive(pid) => Ok(true),
            _ => Err(Diagnostic::new(
                ids::DAEMON_REFUSED,
                format!("could not signal the doze daemon (pid {pid}): {err}"),
            )
            .fix("doze bug writes a report with the daemon's log")),
        };
    }
    wait(key, pid, STOP_WAIT, say).map(|()| true)
}

/// Until the daemon `pid` of `key` has gone, `within` at most, saying now and then what it still waits for.
fn wait(
    key: &StackKey,
    pid: u32,
    within: Duration,
    say: &mut dyn FnMut(String),
) -> Result<(), Diagnostic> {
    let waits_for = || {
        let names = stopping::waits_for(key.dir(), pid).filter(|names| !names.is_empty());
        names.map(|names| listed(&names))
    };
    let start = Instant::now();
    let mut said = start;
    while doze_os::process::alive(pid) {
        let so_far = start.elapsed();
        if so_far > within {
            let of =
                waits_for().map_or_else(String::new, |names| format!(": it waits for {names}"));
            return Err(Diagnostic::new(
                ids::TOO_SLOW,
                format!(
                    "the doze daemon (pid {pid}) did not stop within {}s{of}",
                    within.as_secs()
                ),
            )
            .note("it is still stopping: doze down again waits on, and cuts nothing short")
            .note("doze down --now kills what has not stopped; what that had not saved yet may be lost")
            .fix("doze bug writes a report with its log"));
        }
        if said.elapsed() >= SAY_EVERY {
            said = Instant::now();
            let names = waits_for().unwrap_or_else(|| "doze".into());
            say(format!(
                "waiting for {names} to stop ({}s so far)",
                so_far.as_secs()
            ));
        }
        std::thread::sleep(POLL);
    }
    Ok(())
}

/// Removes the files; says what it removed.
pub(crate) fn clear(files: &[(PathBuf, &'static str)]) -> Vec<String> {
    files
        .iter()
        .filter(|(path, _)| std::fs::remove_file(path).is_ok())
        .map(|(path, what)| format!("{what} ({})", path.display()))
        .collect()
}

/// What [`end_left`] would do.
fn plan_left(plan: &mut Plan, notices: &mut Notices, (home, stack): (&std::path::Path, &Stack)) {
    let cfg = stack.loader.shape(&stack.project).ok();
    let left = left_running::look(stack.key.dir(), cfg.as_ref());
    for (block, pid) in left.processes {
        plan.step(
            &block,
            Op::Do,
            format!("stop pid {pid}"),
            "a stopped daemon left it running; it is asked, and waited for",
        );
    }
    for c in left.containers {
        plan.step(
            &c.block,
            Op::Do,
            format!("stop the container {}", c.container),
            "it is up without doze; it has its own stop time, and its data stays",
        );
    }
    for (_, why) in left.unsure {
        notices.add(format!("not stopped: {why}"));
    }
    if let Some(why) = left.unknown {
        notices.add(why);
    }
    if cfg.is_none() && left_running::may_have_containers(home) {
        notices.add(NOT_LOOKED_AT);
    }
}

/// `doze down --dry-run`: the same decision, said as a plan.
fn plan(
    home: &std::path::Path,
    stack: &Stack,
    (found, now): (&Found, bool),
    notices: &mut Notices,
) -> Result<Plan, Diagnostic> {
    let mut plan = Plan::new("doze down");
    match found {
        Found::Unknown => return Err(unknown()),
        Found::Held(who) => return Err(held(who)),
        Found::Gone(files) => {
            for (path, what) in files {
                plan.step("leftovers", Op::Remove, *what, path.display().to_string());
            }
            plan_left(&mut plan, notices, (home, stack));
            plan.unchanged("the stack (doze is not running)");
        }
        Found::Daemon(pid) => {
            // The daemon answers or is starting; what is awake comes from its snapshot when it answers.
            if let Some(c) = stack.read()? {
                let snap = c
                    .snapshot()
                    .map_err(|e| crate::stack::daemon_error(&e, None))?;
                for v in snap
                    .instances
                    .iter()
                    .filter(|v| crate::cmd::status::awake(&v.state))
                {
                    let how = match now {
                        true => CUT_SHORT,
                        false => "its data stays",
                    };
                    plan.step(&v.name, Op::Do, "sleep", how);
                }
            }
            plan.step(
                "doze",
                Op::Remove,
                format!("stop the daemon (pid {pid})"),
                "nothing is left listening",
            );
        }
    }
    if let Ok(cfg) = stack.loader.shape(&stack.project) {
        for name in doze_daemon::share::owed_goodbye(stack.key.dir(), &cfg) {
            plan.step(
                "doze.hcl",
                Op::Do,
                format!("let go of the shared container {name}"),
                "it is not in doze.hcl any more",
            );
        }
    }
    Ok(plan)
}

#[cfg(all(test, unix))]
#[path = "down_tests.rs"]
mod tests;
