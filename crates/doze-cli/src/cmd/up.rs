//! `doze up [service…]` (Go cmd/doze/up.go): what to start (the names given, or with none the choice of
//! [`remember::choose`]), remembered for the next bare `up`, the daemon started when it is not running (`ctl`,
//! under the stack lock `down` takes too), then each one and everything it needs asked to come up (op `up`: converge,
//! then wake), needs first, a line for each as it is ready. Then it returns: the daemon supervises the stack in the
//! background. `-f` then streams the process logs until Ctrl-C, which only detaches.
//!
//! A running daemon whose doze.hcl changed since it started (a block added, taken out or changed, or a stack-wide setting: `run/blocks.json`
//! against the file) is restarted first, under the stack lock, so `up` converges the stack with the file; what was
//! awake wakes again (`reread.rs`). A file the new daemon would refuse is refused before the old one is stopped. When
//! only a block's `url` changed the daemon reads that again and nothing restarts. Before, it kept the old file, and a new block's name was refused as undeclared. So is
//! one whose module pins doze.lock moved since (`run/modules.pins`): the daemon resolves module builds when it starts.
//!
//! Better than Go: `-f` with `--json` is refused before anything is asked or remembered (Go remembered the run, then
//! refused it); two `up`s at once start one daemon (the stack lock; Go had none); `--dry-run` shows the start.

use crate::cli::args::Up;
use crate::cmd::ask::Asker;
use crate::cmd::drift::Drift;
use crate::cmd::first_start_waits::{self, Cut, Waits};
use crate::cmd::shares::{self, Agreed};
use crate::cmd::taken_data::Decided;
use crate::cmd::{
    down, dry, let_go, logs, moved_folder, moving, no_volume, old_name, remember, reread, stub,
    taken_data, this_terminal, turned_off, twin, unfinished, verbs,
};
use crate::config::whole;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::notice::Notices;
use crate::output::{Done, Mode, Outcome};
use crate::plan::{Op as Step, Plan};
use crate::stack::{self, BootLock, Stack};
use crate::view::View;
use doze_config::Config;
use doze_config::model::COMMAND_ENGINE;
use doze_control::{Connection, Snapshot, Subscription, Topic, Verb};
use doze_daemon::container::let_go::Asked;
use doze_daemon::ctl::{self, RunDir, StackLock};
use doze_daemon::not_loaded::NotLoaded;
use doze_daemon::shares::Yes;
use std::ops::ControlFlow;

/// `--json` is one answer, and `-f` never ends.
fn one_answer(mode: &Mode, a: &Up) -> Result<(), Diagnostic> {
    if a.follow && mode.json {
        return Err(Diagnostic::new(
            ids::FLAGS_DISAGREE,
            "-f streams logs; it can't be combined with --json",
        )
        .fix("doze up --json, then doze logs -f --json"));
    }
    Ok(())
}

/// The stack, unless it would start beside an old state folder of its own that could not be moved.
fn find(ctx: &mut Ctx<'_>, mode: &Mode, a: &Up) -> Result<(Stack, Config), Diagnostic> {
    let (stack, stays) = match moved_folder::answered(a) {
        true => (Stack::find(ctx, mode)?, None),
        false => Stack::find_to_change(ctx, mode, &a.dry)?,
    };
    let cfg = stack.loader.shape(&stack.project)?;
    match stays {
        Some(stays) => Err(stays.refusal()),
        None => Ok((stack, cfg)),
    }
}

pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Up, notices: &mut Notices) -> Outcome {
    one_answer(mode, a)?;
    let (stack, cfg) = find(ctx, mode, a)?;
    let asked = stack::unique(&[&a.services[..], &a.as_is[..]].concat());
    check(&cfg, &asked, a)?;
    stack.fits(&cfg)?;
    let conn = first_look(ctx, mode, &stack, a)?;
    let old_data = match moved_folder::ask(ctx, mode, &cfg, (a, conn.is_some()))? {
        ControlFlow::Break(declined) => return Ok(declined),
        ControlFlow::Continue(decided) => decided,
    };
    let cfg = old_data.named(cfg);
    // What a running daemon would have to read again: doze.hcl changed since it started.
    // A snapshot that cannot be had is no snapshot (Go's `running = nil`): it only adds to what is done.
    let snap = conn.as_ref().and_then(|c| stack::snapshot(c).ok());
    let drift = match &conn {
        Some(c) => drift(ctx, (&stack, &cfg), (c, snap.as_ref())),
        None => Drift::default(),
    };
    if drift.reason().is_some() {
        // The restart asks it again, right before it stops anything; asked here too, a refused file is not planned,
        // asked about or remembered.
        reread::judge(ctx, &stack)?;
    }
    let made_again = warn((ctx, mode), notices, (&cfg, &old_data), &asked);
    let (given, leaves) = given(a)?;
    let run = (&stack, &cfg);
    let dir = remember::record_dir(&cfg, stack.key.dir());
    let last = remember::record_dir(&old_data.starts_with(&cfg), stack.key.dir());
    let targets = match asked.is_empty() {
        true => chosen(ctx, mode, notices, (&cfg, &last), a),
        false => asked.clone(),
    };
    let closure = starts(&cfg, &targets);
    if a.dry.dry_run {
        goes(notices, &made_again);
        let cut = match (&conn, drift.differs()) {
            (Some(c), Some(_)) => {
                first_start_waits::cut_by_a_restart((c, false), &cfg, snap.as_ref(), &drift)
            }
            _ => Vec::new(),
        };
        let known = ((&drift, &cut[..]), given.as_ref(), closure, &old_data);
        let (it, named) = ((a, snap, conn.is_none()), (&targets[..], &asked[..]));
        return planned(ctx, notices, it, run, named, known);
    }
    let agreed = shares::agree(ctx, mode, notices, &cfg, given, shares::UNTOUCHED)?;
    if agreed == Agreed::No {
        return Ok(shares::declined(ctx, mode));
    }
    if let Some(declined) = data(ctx, mode, run, &old_data, (&closure, leaves.as_ref()))? {
        return Ok(declined);
    }
    let asks = agreed == Agreed::Nothing;
    if !shares::settle(ctx, mode, notices, &cfg, agreed, shares::UNTOUCHED)? {
        return Ok(shares::declined(ctx, mode));
    }
    // Nobody says no after this.
    let read_again = old_data.act(ctx, &stack, &cfg)?;
    let cfg = read_again.unwrap_or(cfg);
    let run = (&stack, &cfg);
    // Held while the daemon starts and the stack boots, so a `down` never stops it half-way; taken after the question
    // and the image of a shared container that changes, so a `down` elsewhere waits for neither.
    let (lock, (conn, snap, drift)) = in_turn(ctx, mode, run, conn, &a.as_is)?;
    remember::remember_up(ctx, notices, (&cfg, &dir), &targets, snap.as_ref());
    let (conn, again, lock) = match conn {
        Some(c) => converge(ctx, mode, run, c, &drift).map(|(c, again)| (c, again, lock))?,
        None => match first(ctx, mode, notices, run, (asks, lock))? {
            Some((c, lock)) => (c, Vec::new(), lock),
            None => return Ok(shares::declined(ctx, mode)),
        },
    };
    remember::remember_started(ctx, &dir);
    let what = (targets, again, closure, made_again);
    let done = wakes(ctx, mode, notices, (a, run), (conn, lock), what)?;
    crate::after_restart::item::at_up(ctx, &dir, notices);
    Ok(done)
}

/// The stack's daemon, when it runs. One that is stopping is waited for first, but by a dry run: its last moment is no
/// answer, and what is moved or asked about then is not in use any more.
fn first_look(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    stack: &Stack,
    a: &Up,
) -> Result<Option<Connection>, Diagnostic> {
    if !a.dry.dry_run {
        down::until_stopped(ctx, mode, &stack.key)?;
    }
    down::open_unless_stopping(stack, mode.timeout)
}

/// Wakes `closure` in the daemon that runs now, with what a restart put to sleep (`again`), and without what is off when
/// nothing was named. `made_again` were to lose what they wrote: what became of that is said.
fn wakes(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    notices: &mut Notices,
    (a, (stack, cfg)): (&Up, (&Stack, &Config)),
    (conn, lock): (Connection, StackLock),
    (targets, again, closure, made_again): (Vec<String>, Vec<String>, Vec<String>, Vec<String>),
) -> Outcome {
    let now = as_it_runs(notices, (stack, cfg));
    let cfg = now.as_ref().unwrap_or(cfg);
    let mut closure = with(cfg, targets, again).unwrap_or(closure);
    this_terminal::not_taken(ctx, notices, stack);
    let plain = a.services.is_empty();
    if let Some(snap) = stack::snapshot(&conn).ok().filter(|_| plain) {
        closure = turned_off::without(&ctx.home, notices, (cfg, &snap), closure);
    }
    let done = boot(ctx, mode, (stack, cfg), conn, (&closure, a), lock)?;
    went(notices, cfg, &made_again);
    no_volume::once(&stack.run_dir(), cfg, notices);
    Ok(done)
}

/// The stack's lock, and its daemon as it is then ([`now`]). One that has to be restarted is not while a first start is at
/// work, which that would cut: it is waited for, without the lock, so that whoever stops or decides something can.
fn in_turn(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    run: (&Stack, &Config),
    mut conn: Option<Connection>,
    as_is: &[String],
) -> Result<(StackLock, Now), Diagnostic> {
    let mut waits = Waits::default();
    loop {
        let lock = stack::lock(ctx, run.0)?;
        down::until_stopped(ctx, mode, &run.0.key)?;
        let is = now(ctx, mode, run, conn)?;
        let (Some(c), Some(why)) = (&is.0, is.2.differs()) else {
            return Ok((lock, is));
        };
        let asked = known(as_is, is.1.as_ref());
        unfinished::use_as_is(ctx, mode, c, &asked)?;
        let cut = first_start_waits::cut_by_a_restart((c, true), run.1, is.1.as_ref(), &is.2);
        if cut.is_empty() {
            return Ok((lock, is));
        }
        drop(lock);
        waits.a_moment(ctx, mode, &why, &cut)?;
        conn = is.0;
    }
}

/// Those of `names` that the running daemon has: one that is new in doze.hcl is the next daemon's.
fn known(names: &[String], snap: Option<&Snapshot>) -> Vec<String> {
    let has = |n: &&String| snap.is_some_and(|s| s.instances.iter().any(|v| v.name == **n));
    names.iter().filter(has).cloned().collect()
}

/// What a dry run knows: how doze.hcl differs and which first starts a restart for that would cut, what was agreed to, what
/// is to be awake, and whose old data it uses.
type Known<'a> = (
    (&'a Drift, &'a [Cut]),
    Option<&'a Yes>,
    Vec<String>,
    &'a Decided,
);

/// A connection to the stack's daemon, what it runs, and how that differs from doze.hcl.
type Now = (Option<Connection>, Option<Snapshot>, Drift);

/// The daemon that `conn` was to as it is now, under the stack lock: while this one asked, or waited for the lock, another
/// `doze up` may have put another daemon there, a `doze down` none, and somebody may use the project.
fn now(
    ctx: &Ctx<'_>,
    mode: &Mode,
    run: (&Stack, &Config),
    conn: Option<Connection>,
) -> Result<Now, Diagnostic> {
    if conn.is_none() {
        return Ok((None, None, Drift::default()));
    }
    drop(conn);
    let Some(conn) = run.0.open(mode.timeout)? else {
        return Ok((None, None, Drift::default()));
    };
    let snap = stack::snapshot(&conn).ok();
    let drift = drift(ctx, run, (&conn, snap.as_ref()));
    Ok((Some(conn), snap, drift))
}

/// The yes that each flag is, before anything is asked.
fn given(a: &Up) -> Result<(Option<Yes>, Option<moving::Yes>), Diagnostic> {
    Ok((
        shares::given(a.change_shared, a.change_shared_as.as_deref())?,
        moving::given(a.data_agreed, a.data_agreed_as.as_deref())?,
    ))
}

/// What comes up when nothing is named.
fn chosen(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    notices: &mut Notices,
    of: (&Config, &std::path::Path),
    a: &Up,
) -> Vec<String> {
    let quiet = Mode {
        // A plan never asks: it shows what the default answer (yes: last time's set) starts.
        yes: mode.yes || a.dry.dry_run,
        ..mode.clone()
    };
    remember::choose(ctx, &quiet, notices, of, (a.last, a.all))
}

/// doze.hcl as the daemon that runs now has it, when it moved ports: which each block was given is that daemon's to say, and
/// what was said of them before it started was only likely.
fn as_it_runs(notices: &mut Notices, (stack, cfg): (&Stack, &Config)) -> Option<Config> {
    if cfg.moved_ports.is_empty() {
        return None;
    }
    let now = stack.loader.shape(&stack.project).ok()?;
    notices.instead(&cfg.start_warnings, &now.start_warnings);
    Some(now)
}

/// How the running stack, as `snap` has it, differs from doze.hcl, from where its shared containers are reached now, and from
/// one that a person started.
fn drift(
    ctx: &Ctx<'_>,
    (stack, cfg): (&Stack, &Config),
    (conn, snap): (&Connection, Option<&Snapshot>),
) -> Drift {
    let now = snap.map_or(&[][..], |s| &s.instances);
    let awake = now.iter().any(|v| crate::cmd::status::awake(&v.state));
    // The app has an environment of its own, which is no terminal's.
    let by_app = ctx.var(doze_os::shell_env::NOTE_ENV).is_some();
    let no_terminal =
        snap.is_some() && !awake && !by_app && crate::after_restart::runs_asleep(stack.key.dir());
    Drift::of(stack, cfg, conn)
        .with_moved(shares::moved(ctx, cfg, now))
        .with_terminal(no_terminal)
}

/// Asks about the data that a start would take from another project, or leave behind; `Some`: the answer was no.
fn data(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    (stack, cfg): (&Stack, &Config),
    old: &Decided,
    (closure, leaves): (&[String], Option<&moving::Yes>),
) -> Result<Option<Done>, Diagnostic> {
    match let_go::ask(ctx, mode, (cfg, closure), Asked::Start)? {
        Some(declined) => Ok(Some(declined)),
        None => {
            let with = old.starts_with(cfg);
            let its = RunDir::of(&remember::record_dir(&with, stack.key.dir()));
            moving::ask(ctx, mode, (&its, &with), leaves)
        }
    }
}

/// A container that starts without what it needs is said before anything starts (doze lint says it too), and one that
/// starts without the data it has now. Those that are made again and lose all they wrote come back: that is said once it is so.
fn warn(
    (ctx, mode): (&Ctx<'_>, &Mode),
    notices: &mut Notices,
    (cfg, old): (&Config, &Decided),
    asked: &[String],
) -> Vec<String> {
    for name in asked.iter().filter(|n| by_hand(cfg, n)) {
        notices.add(format!("{name} runs by hand: doze task {name}"));
    }
    let starts = cfg.start_warnings.iter().cloned();
    for w in starts.chain(crate::cmd::first_start::warnings(cfg)) {
        notices.add(w);
    }
    for line in moved_folder::notice(ctx, mode, cfg, old) {
        notices.add_data(line);
    }
    for (name, from) in doze_daemon::container::inherited_by(cfg) {
        notices.add_data(format!(
            "{name} goes on with the container and the data of the project that was in {} and had the same stack name, {}. If this is another project, give it a `stack` name of its own: it then starts beside that data, empty. A reset of {name} here deletes it",
            doze_os::fs::shown(&from),
            cfg.stack()
        ));
    }
    let (all, silent) = doze_daemon::container::unseen_by(cfg);
    if let Some(why) = silent {
        notices.add(format!(
            "whether a container is made again without its data is not known: {why}"
        ));
    }
    let mut made_again = Vec::new();
    for (title, lost) in all {
        if !lost.unseen.is_empty() {
            notices.add_data(doze_config::unseen::without(&title, &lost.unseen));
        }
        if lost.all {
            made_again.push(title);
        }
    }
    made_again
}

/// Of each container that its next start makes again.
fn goes(notices: &mut Notices, all: &[String]) {
    for title in all {
        notices.add_data(format!(
            "{title} is made again when it next starts, for its block changed: what it wrote is deleted then, for it has no volume"
        ));
    }
}

/// What became of those that were to be made again: one that did not start still has what it wrote.
fn went(notices: &mut Notices, cfg: &Config, all: &[String]) {
    if all.is_empty() {
        return;
    }
    let (still, silent) = doze_daemon::container::unseen_by(cfg);
    // Then nobody knows, and the start has said that the engine does not answer.
    if silent.is_some() {
        return;
    }
    let is_there = |title: &String| still.iter().any(|(t, lost)| t == title && lost.all);
    let (not_yet, made): (Vec<String>, Vec<String>) = all.iter().cloned().partition(is_there);
    goes(notices, &not_yet);
    for title in made {
        notices.add_data(format!(
            "{title} was made again, for its block changed: what it had written is deleted, for it has no volume"
        ));
    }
}

/// Whether what is off stays so when `doze up` has brought the daemon to doze.hcl: a restart of a person's own forgets it.
fn keeps_off(stack: &Stack, drift: &Drift) -> bool {
    drift.differs().is_none() || crate::after_restart::runs_asleep(stack.key.dir())
}

/// What comes up when a restart put `again` to sleep: that comes up with what was asked, if doze.hcl still declares it.
/// `None` when it put nothing to sleep.
fn with(cfg: &Config, targets: Vec<String>, again: Vec<String>) -> Option<Vec<String>> {
    if again.is_empty() {
        return None;
    }
    let declared = crate::cmd::declared::names(cfg);
    let mut all = targets;
    all.extend(again.into_iter().filter(|n| declared.contains(n)));
    Some(starts(cfg, &stack::unique(&all)))
}

/// What comes up with `targets`: they and what they need, but for a task that is run by hand, which `up` does not run.
fn starts(cfg: &Config, targets: &[String]) -> Vec<String> {
    let mut all = remember::closure(cfg, targets);
    all.retain(|n| !by_hand(cfg, n));
    all
}

fn by_hand(cfg: &Config, name: &str) -> bool {
    remember::by_hand(cfg).iter().any(|n| n == name)
}

/// The stack as it is while nothing of it runs.
fn not_running(cfg: &Config) -> Snapshot {
    Snapshot {
        instances: crate::cmd::declared::views(cfg),
        ..Snapshot::default()
    }
}

/// `--dry-run`: what wakes, with what comes before that in front. `snap`: the stack as it runs; `starts`: it does not.
fn planned(
    ctx: &Ctx<'_>,
    notices: &mut Notices,
    (a, snap, starts): (&Up, Option<Snapshot>, bool),
    (stack, cfg): (&Stack, &Config),
    (targets, asked): (&[String], &[String]),
    ((drift, cut), given, mut closure, old_data): Known<'_>,
) -> Outcome {
    let snap = snap.unwrap_or_else(|| not_running(cfg));
    if asked.is_empty() && keeps_off(stack, drift) {
        closure = turned_off::without(&ctx.home, notices, (cfg, &snap), closure);
    }
    let command = moved_folder::command(a);
    let mut plan = dry::wake_as(&command, &snap, &closure, (targets, asked), starts);
    reread_step(&mut plan, drift);
    for c in cut.iter().rev() {
        let what = format!("wait for the first start of {}", c.name);
        plan.step_first(&c.name, Step::Do, what, &c.why);
    }
    shares::steps(ctx, &mut plan, notices, cfg, given)?;
    moving::steps(&mut plan, stack, &old_data.starts_with(cfg))?;
    moved_folder::steps(ctx, &mut plan, cfg, old_data);
    let_go::steps(&mut plan, cfg, &closure);
    Ok(Done::ok(View::Plan(plan)))
}

/// What the running daemon does about a doze.hcl that changed since it read it, before anything wakes.
fn reread_step(plan: &mut Plan, drift: &Drift) {
    if let Some(why) = drift.reason() {
        let detail = format!("{why}; what is awake wakes again");
        plan.step_first("doze", Step::Do, "restart the daemon", detail);
    } else if let Some(urls) = drift.urls() {
        let what = format!("read {urls} again");
        plan.step_first("doze", Step::Do, what, "nothing restarts for it");
    }
}

/// The running daemon, brought to doze.hcl as it is now: restarted when what differs takes that, else asked to read the
/// `url`s that changed again. The connection and what was awake before a restart, to bring up again. The caller holds
/// the stack lock.
fn converge(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    (stack, cfg): (&Stack, &Config),
    conn: Connection,
    drift: &Drift,
) -> Result<(Connection, Vec<String>), Diagnostic> {
    let differs = drift.differs();
    let conn = match drift.terminal().filter(|_| differs.is_none()) {
        None => conn,
        Some(why) => {
            let (conn, new) = reread::in_its_place(ctx, mode, stack, conn)?;
            if !new {
                return Ok((conn, Vec::new()));
            }
            if !mode.quiet {
                let line = reread::said(&why, &[]);
                let _ = writeln!(ctx.err, "{}", mode.err().dim(&line));
            }
            return Ok((conn, Vec::new()));
        }
    };
    let why = match (differs, drift.urls_reason()) {
        (Some(why), _) => why,
        (None, None) => return Ok((conn, Vec::new())),
        (None, Some(_)) if reread::urls(stack, cfg, &conn) => {
            if !mode.quiet {
                let urls = drift.urls().unwrap_or_default();
                let file = drift.file();
                let line = format!("read {urls} again from {file}; nothing restarted for it");
                let _ = writeln!(ctx.err, "{}", mode.err().dim(&line));
            }
            return Ok((conn, Vec::new()));
        }
        (None, Some(urls)) => urls,
    };
    let why = why.as_str();
    // Those that are not waited for ([`in_turn`]).
    let snap = conn.snapshot().ok();
    unfinished::says_what_is_cut(ctx, Some(cfg), snap.as_ref(), &[]);
    let r = reread::restart(ctx, mode, stack, conn, (why, "doze up"))?;
    if !mode.quiet {
        let line = reread::said(why, &r.lost);
        let _ = writeln!(ctx.err, "{}", mode.err().dim(&line));
    }
    Ok((r.conn, r.awake))
}

/// The daemon of a stack that was not running, started. The one for the shared containers may not have been either, and
/// runs now: what it was not there to say before is asked now (`asks`), while nothing is awake, and without the stack
/// `lock`: nobody else waits for the answer, or for an image. `None`: the answer was no.
fn first(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    notices: &mut Notices,
    (stack, cfg): (&Stack, &Config),
    (asks, lock): (bool, StackLock),
) -> Result<Option<(Connection, StackLock)>, Diagnostic> {
    let conn = start(ctx, mode, stack, How::Person)?;
    if !asks {
        return Ok(Some((conn, lock)));
    }
    drop(lock);
    let note = "doze runs the stack, and woke nothing of it";
    let agreed = shares::agree(ctx, mode, notices, cfg, None, note)?;
    if !shares::settle(ctx, mode, notices, cfg, agreed, note)? {
        return Ok(None);
    }
    Ok(Some((conn, stack::lock(ctx, stack)?)))
}

/// How a daemon is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum How {
    /// By a person.
    Person,
    /// By a person, in the place of one that brought the project back after a restart: what was off and pinned stays so.
    InItsPlace,
    /// With nobody there, after a restart.
    Asleep,
}

/// Starts the stack's daemon (Go `startDaemon`), the caller holding the stack lock ([`stack::lock`]), unless another
/// `up` started it while this one waited for the lock, and connects to it.
pub(crate) fn start(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    stack: &Stack,
    how: How,
) -> Result<Connection, Diagnostic> {
    spawn(ctx, mode, stack, how).map(|(c, _)| c)
}

/// Starts the stack's daemon with nobody there (`crate::after_restart`), the caller holding the stack lock.
pub(crate) fn start_asleep(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    stack: &Stack,
) -> Result<(), Diagnostic> {
    spawn(ctx, mode, stack, How::Asleep).map(drop)
}

/// [`start`] or [`start_asleep`], and whether this call spawned the daemon (false: another doze had started
/// it).
fn spawn(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    stack: &Stack,
    how: How,
) -> Result<(Connection, bool), Diagnostic> {
    let run = stack.run_dir();
    // No local control socket on this system yet (Windows: the named pipe): said, nothing started.
    if let Err(e) = doze_os::local::LocalStream::connect(&run.socket())
        && e.kind() == std::io::ErrorKind::Unsupported
    {
        return Err(stub::not_built("doze up", stub::Needs::Daemon)
            .note("this system has no local control socket for the daemon yet"));
    }
    let refused = |what: String| {
        Diagnostic::new(ids::DAEMON_REFUSED, what)
            .fix("doze bug writes a report with the daemon's log")
    };
    down::until_stopped(ctx, mode, &stack.key)?;
    if let Some(c) = stack.open(mode.timeout)? {
        return Ok((c, false));
    }
    let cfg = stack.loader.shape(&stack.project)?;
    taken_data::whole(std::path::Path::new(&cfg.data_dir))?;
    old_name::refuse(ctx, stack)?;
    moving::refuse(stack, &cfg, None)?;
    moved_folder::refuse(ctx, mode, &cfg)?;
    twin::refuse(&ctx.home, stack, &cfg)?;
    // What the daemon would refuse to start with is said at its line here, not from its log.
    // Nobody reads that of one that starts asleep, and it costs a load of every module.
    if how != How::Asleep {
        whole::starts(ctx, &stack.loader, &stack.project)?;
    }
    taken_data::remember_folder(ctx, &cfg);
    let exe = ctx.host.daemon_exe().ok_or_else(|| {
        refused("could not find this doze program to start the daemon with".into())
    })?;
    let config = ctx.cwd.join(
        stack
            .project
            .source
            .as_ref()
            .unwrap_or(&stack.project.config),
    );
    let vars: Vec<(String, String)> = mode.vars.clone().into_iter().collect();
    let start = ctl::Start {
        exe: &exe,
        config: &config,
        vars: &vars,
        asleep: how == How::Asleep,
        in_its_place: how == How::InItsPlace,
    };
    // A first start on a fresh doze home fetches the stack's modules before the daemon serves: what it says of that
    // is relayed as `up` relays a waking service's downloads, so the wait has a reason on screen.
    let (paint, quiet) = (mode.err(), mode.quiet);
    let err = &mut *ctx.err;
    let mut say = |line: &str| {
        if let Some(line) = crate::cmd::progress::relayed(line).filter(|_| !quiet) {
            let _ = writeln!(err, "  {}", paint.dim(&format!("› {line}")));
            let _ = err.flush();
        }
    };
    ctl::start_relaying(&run, &start, &mut say).map_err(|e| match NotLoaded::of(&e) {
        Some(why) => not_loaded(why),
        None => refused(format!("the doze daemon did not start: {e}")),
    })?;
    Ok((stack.require(mode.timeout, "doze up")?, true))
}

/// A stack that did not load: nothing is wrong with doze, and there is nothing to report.
fn not_loaded(why: NotLoaded) -> Diagnostic {
    match why {
        NotLoaded::Mistake(what) => {
            let (first, rest) = what.split_once('\n').unwrap_or((&what, ""));
            let first = first.strip_prefix("Error: ").unwrap_or(first);
            let d = Diagnostic::new(ids::CONFIG_INVALID, first);
            let d = rest.lines().fold(d, |d, l| d.note(l));
            d.fix("put that right in doze.hcl, then doze up")
        }
        NotLoaded::Unreached { module, why } => Diagnostic::new(
            ids::REGISTRY_UNREACHABLE,
            format!("the {module} module could not be downloaded, so nothing was started"),
        )
        .note(why)
        .note("doze.hcl is fine: a module is downloaded once, at the first start, and then starts with no network")
        .note("until then, a stack without that module starts, if its images are on this machine")
        .fix("check the network (doze doctor asks the registry), then doze up"),
    }
}

/// The stack's daemon for a command that needs it running (`env`, `wake`, `reset`…): connected to, or started when
/// it is down (under the stack lock, as `up` starts it), which is said on stderr. Nothing wakes.
pub(crate) fn start_for(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    stack: &Stack,
    what: &str,
) -> Result<Connection, Diagnostic> {
    start_for_spawned(ctx, mode, stack, what).map(|(c, _)| c)
}

/// [`start_for`], and whether this call started the daemon (false: it was running, or another doze started it while
/// this one waited for the stack lock). Only a daemon this run started is one it may stop after itself.
pub(crate) fn start_for_spawned(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    stack: &Stack,
    what: &str,
) -> Result<(Connection, bool), Diagnostic> {
    down::until_stopped(ctx, mode, &stack.key)?;
    if let Some(c) = stack.open(mode.timeout)? {
        return Ok((c, false));
    }
    stack.fits(&stack.loader.shape(&stack.project)?)?;
    if let Some(stays) = old_name::adopt(ctx, &stack.project, &stack.key) {
        return Err(stays.refusal());
    }
    let _lock = stack::lock(ctx, stack)?;
    let (c, spawned) = spawn(ctx, mode, stack, How::Person)?;
    if spawned {
        remember::remember_started(ctx, stack.key.dir());
    }
    if spawned && !mode.quiet {
        let line = format!("started the doze daemon for {what}");
        let _ = writeln!(ctx.err, "{}", mode.err().dim(&line));
    }
    Ok((c, spawned))
}

/// Asks for each of `closure` in turn, a line for each, then the background line, or the logs with `-f`.
fn boot(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    (stack, cfg): (&Stack, &Config),
    conn: Connection,
    (closure, a): (&[String], &Up),
    lock: StackLock,
) -> Outcome {
    let ask = Asker::new(conn, ctx, mode);
    unfinished::use_as_is(ctx, mode, &ask.conn, &a.as_is)?;
    let mut lock = BootLock::of(stack, lock);
    let label = |name: &str| {
        if cfg.task(name).is_some() {
            ("done", "done")
        } else {
            ("awake", "awake")
        }
    };
    let under = (stack, &ask, Some(&mut lock));
    let mut done = verbs::timed_under(ctx, mode, under, Verb::Up, closure, &label)?;
    said_if_stopped(&mut done, &lock);
    if ctx.interactive()
        && !mode.json
        && let View::Verbs(r) = &mut done.view
        && !r.refused.is_empty()
    {
        // A `down` elsewhere waits for nobody's answer.
        drop(lock);
        let again = r.refused.clone().ask(ctx, mode, &ask, r)?;
        if again.is_empty() {
            return Ok(done);
        }
        lock = BootLock::of(stack, stack::lock(ctx, stack)?);
        let under = (stack, &ask, Some(&mut lock));
        done = verbs::timed_under(ctx, mode, under, Verb::Up, &again, &label)?;
        said_if_stopped(&mut done, &lock);
    }
    let (View::Verbs(r), None) = (&done.view, &done.problem) else {
        return Ok(done);
    };
    let p = mode.out();
    if !mode.json && !mode.quiet {
        for line in crate::cmd::trust_hint::once(cfg, p) {
            r.say(ctx.out, &line);
        }
    }
    if !a.follow {
        let line = format!(
            "{} up — supervised in the background. {}",
            p.dim("›"),
            p.dim("doze status shows it · doze down stops it")
        );
        r.say(ctx.out, &line);
        return Ok(done);
    }
    drop(lock); // following the logs holds nothing: a `down` from another terminal stops the stack
    follow(ctx, mode, &ask, &processes(cfg, closure));
    Ok(done)
}

/// What went wrong may be that somebody stopped the stack. A first start that was not finished never is that.
fn said_if_stopped(done: &mut Done, lock: &BootLock) {
    let refused = matches!(&done.view, View::Verbs(r) if !r.refused.is_empty());
    if !refused {
        done.problem = done.problem.take().map(|d| unless_stopped(d, lock));
    }
}

/// `d`, or that somebody stopped the stack meanwhile. That shows as a connection that is cut, or, a moment before, as a
/// start that failed: what that one said is told too, as it may have failed for its own reason.
fn unless_stopped(d: Diagnostic, lock: &BootLock) -> Diagnostic {
    let cut = d.id == ids::DAEMON_UNREADABLE;
    if !(if cut {
        lock.was_stopped()
    } else {
        lock.is_stopped()
    }) {
        return d;
    }
    let stopped = Diagnostic::new(
        ids::DAEMON_DOWN,
        "the stack was stopped before all of it was up",
    )
    .fix("doze up");
    if cut {
        stopped
    } else {
        stopped.note(d.message)
    }
}

/// Go's checks, in Go's order: the names are declared (exit 4), `--last`/`--all` go with a bare `up` (exit 2), and a
/// bare `up` has something to start.
fn check(cfg: &Config, asked: &[String], a: &Up) -> Result<(), Diagnostic> {
    if !asked.is_empty() {
        stack::check_declared(&crate::cmd::declared::names(cfg), asked)?;
        if a.last || a.all {
            return Err(Diagnostic::new(
                ids::FLAGS_DISAGREE,
                "--last and --all choose for a bare doze up; drop them, or the names",
            )
            .fix(format!("doze up {}", asked.join(" "))));
        }
        return Ok(());
    }
    if remember::enabled_names(cfg).is_empty() {
        return Err(Diagnostic::new(
            ids::NOTHING_TO_DO,
            "nothing to bring up (no enabled services declared)",
        )
        .fix(stack::ADD_ONE));
    }
    Ok(())
}

/// The process services among `closure`, in its order (Go `processNames`).
fn processes(cfg: &Config, closure: &[String]) -> Vec<String> {
    closure
        .iter()
        .filter(|n| cfg.instance(n).is_some_and(|i| i.ty == COMMAND_ENGINE))
        .cloned()
        .collect()
}

/// `up -f`: the process logs as they are written, until Ctrl-C, which only detaches (the stack keeps running). A
/// stream that ends early is said; `up` itself succeeded.
fn follow(ctx: &mut Ctx<'_>, mode: &Mode, ask: &Asker, procs: &[String]) {
    let p = mode.out();
    if procs.is_empty() {
        let line = "up — no app or service to follow; doze logs -f shows what the rest prints";
        let _ = writeln!(ctx.out, "{}", p.dim(line));
        return;
    }
    let line = "streaming logs — press Ctrl-C to detach (the stack keeps running)";
    let _ = writeln!(ctx.out, "{}", p.dim(line));
    let sub = Subscription {
        names: procs.to_vec(),
        backlog: -1,
        ..Subscription::to(&[Topic::Logs])
    };
    let page = logs::Page::of(ctx, procs);
    let ended = logs::follow(ctx, mode, (&ask.conn, Some(&sub), None), None, &page);
    let problem = match ended {
        Ok(d) => d.problem,
        Err(d) => Some(d),
    };
    if let Some(d) = problem {
        let e = mode.err();
        let _ = writeln!(ctx.err, "{} log stream ended: {}", e.fail("✗"), d.message);
    }
    let line = "detached — the stack keeps running. doze down to stop";
    let _ = writeln!(ctx.out, "\n{}", p.dim(line));
}
