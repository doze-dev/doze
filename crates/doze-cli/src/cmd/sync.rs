//! `doze sync [service] [-y] [--dry-run]` (Go cmd/doze/sync.go): the stack brought in line with doze.hcl, through the
//! daemon's `apply` (each module creates what is new, updates what changed, and drops what it applied before and is no
//! longer declared; a service turned off is left alone). Names are checked against doze.hcl first (exit 4).
//!
//! As Go: the change list first (the daemon's `plan` op: each module's own objects against what was applied, nothing
//! woken or written), then "no changes" and exit 0 when it is empty, else the question (a terminal; exit 9 with no
//! one to answer and no `-y`). `--dry-run` is the list. With doze stopped the daemon is started for it and stopped
//! after, as Go's own runtime was. A daemon with no `plan` op ("unknown op") is an older doze (the Go one): sync does
//! not drive it, and says that `doze down && doze up` moves the stack onto this doze.
//!
//! First of all ([`Drift`]), as Go's `renderBlocks`: which blocks of doze.hcl differ from what the running daemon started with
//! (its `run/blocks.json`), and what applying them does. The daemon reads doze.hcl once, when it starts, so an edited
//! block takes a restart, which `doze up` does (`reread.rs`). What sync would compare and apply is then the file as it was,
//! so it applies nothing, says what is not made yet, and exits 1 ([`Drift::behind`]). So does a module pin
//! doze.lock moved since (`doze modules upgrade`, a pulled lock): the daemon resolves each module's build when it starts,
//! and records the pins it read (`run/modules.pins`, doze-daemon's `started_pins`). Not against a Go daemon (its prints are
//! made another way, so every block would read as changed). A daemon that another build of doze started is said to be one,
//! and sync goes on when nobody edited anything. Where that is not recorded it says that it cannot tell.

use crate::cli::args::Sync;
use crate::cmd::drift::Drift;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode, Outcome};
use crate::plan::{Op as Step, Plan};
use crate::stack::{self, Stack};
use crate::view::View;
use doze_control::{ChangeView, Connection, Error, Op, Request, Snapshot, Verb};

/// Nothing to change, of what the daemon read when it started.
const CANNOT_TELL: &str = "no changes to what the stack started with. An older doze started it and did not note what it read, so doze cannot tell\nwhether doze.hcl was edited since: doze up starts it with what doze.hcl says now\n";

pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Sync) -> Outcome {
    let names: Vec<String> = a.service.iter().cloned().collect();
    // The names first, as every command checks them (and doze.hcl, exit 5), before anything is asked or started.
    let stack = Stack::find(ctx, mode)?;
    stack::check_offline(&stack, &names)?;
    crate::cmd::shares::settled(ctx, &stack.loader.shape(&stack.project)?)?;
    let mut spawned = false;
    let done = synced(ctx, mode, a, &names, &mut spawned);
    if spawned {
        // Started by this sync (not one another doze started meanwhile): stopped again, as Go's own runtime stopped
        // everything it ran. Also after a Ctrl-C at the question, which reads as "no".
        let stopped = stop(ctx, &stack);
        let done = done?;
        stopped?;
        return Ok(done);
    }
    done
}

/// Everything after the daemon is there: the plan, the question, the apply. `spawned` says whether this run started
/// the daemon, as soon as it is known.
fn synced(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    a: &Sync,
    names: &[String],
    spawned: &mut bool,
) -> Outcome {
    let target = a.service.clone().unwrap_or_default();
    let (stack, cfg, conn, started) =
        crate::cmd::env::opened_spawned(ctx, mode, names, "doze sync")?;
    *spawned = started;
    // With a daemon this run started, Ctrl-C (at the question, or while the plan is made) ends the sync, not doze: the
    // daemon is stopped before doze exits. A second Ctrl-C still ends doze at once.
    let interrupt = if started {
        ctx.host.watch_interrupt()
    } else {
        doze_os::interrupt::Interrupt::never()
    };
    let snap = stack::snapshot(&conn)?;
    let subject = (!target.is_empty()).then_some(target.as_str());
    let (mut behind, mut cannot_tell) = (None, false);
    match planned(&conn, &target).map_err(|e| stack::daemon_error(&e, subject))? {
        Some(changes) => {
            // One that this run started read the file just now.
            if !started {
                let drift = Drift::of(&stack, &cfg, &conn).about(&cfg, &target);
                if !mode.json && !mode.quiet {
                    let _ = write!(ctx.out, "{}", drift.human(mode.out()));
                }
                (behind, cannot_tell) = (drift.behind(), drift.cannot_tell());
            }
            let plan = plan(&snap, &changes, &target);
            if a.dry.dry_run {
                return Ok(Done {
                    view: View::Plan(plan),
                    problem: behind,
                });
            }
            if let Some(d) = behind {
                return Err(d.note("nothing was applied"));
            }
            if changes.is_empty() {
                let line = match cannot_tell {
                    true => CANNOT_TELL,
                    false => "no changes — declared structure is up to date\n",
                };
                return Ok(Done::ok(View::Raw(line.to_owned())));
            }
            if !mode.json {
                let _ = write!(ctx.out, "{}", plan.steps(mode.out()));
                let _ = ctx.out.flush();
            }
            if interrupt.raised()
                || (!mode.yes && !confirm(ctx, mode, &target, "Apply these changes?", &interrupt)?)
                || interrupt.raised()
            {
                return Ok(cancelled(ctx));
            }
        }
        None => return Err(older_daemon()),
    }
    conn.run_verb(Verb::Sync, &target)
        .map_err(|e| stack::daemon_error(&e, subject))?;
    let line = format!("{} sync complete", mode.out().ok("✓"));
    Ok(Done::ok(View::Raw(format!("{line}\n"))))
}

/// The daemon's change list for `target` (empty: the stack), or `None` from a daemon without the `plan` op (Go's).
pub(crate) fn planned(conn: &Connection, target: &str) -> Result<Option<Vec<ChangeView>>, Error> {
    match conn.call(Request::on(Op::Plan, target)) {
        Ok(r) => Ok(Some(r.changes)),
        Err(Error::Daemon { message, .. }) if message.starts_with("unknown op") => Ok(None),
        Err(e) => Err(e),
    }
}

/// The change list as a plan: a group per instance (`db (postgres)`), a step per object (`+ database shop`), in the
/// order apply makes them; each declared module that would not change is listed as having nothing to change.
pub(crate) fn plan(snap: &Snapshot, changes: &[ChangeView], target: &str) -> Plan {
    let title = |name: &str| match stack::declared(snap).find(|v| v.name == name) {
        Some(v) if !v.engine.is_empty() => format!("{name} ({})", v.engine),
        _ => name.to_owned(),
    };
    let mut plan = Plan::new(if target.is_empty() {
        "doze sync".to_owned()
    } else {
        format!("doze sync {target}")
    });
    for c in changes {
        let step = match c.change.as_str() {
            "create" => Step::Add,
            "delete" => Step::Remove,
            _ => Step::Change,
        };
        plan.step(
            &title(&c.instance),
            step,
            format!("{} {}", c.kind, c.name),
            "",
        );
    }
    let quiet = stack::declared(snap).filter(|v| {
        v.kind == "module"
            && doze_control::words::look(v) != doze_display::Look::Off
            && (target.is_empty() || v.name == target)
            && !changes.iter().any(|c| c.instance == v.name)
    });
    for v in quiet {
        plan.unchanged(&title(&v.name));
    }
    plan
}

/// Asks on a terminal; refuses where no one can answer (exit 9).
fn confirm(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    target: &str,
    question: &str,
    interrupt: &doze_os::interrupt::Interrupt,
) -> Result<bool, Diagnostic> {
    if ctx.interactive() && !mode.json {
        let _ = write!(ctx.err, "{question} [y/N] ");
        let _ = ctx.err.flush();
        if let Some(yes) = ctx.host.ask_or(interrupt) {
            return Ok(yes);
        }
    }
    Err(Diagnostic::new(
        ids::NEEDS_YES,
        "sync needs confirmation and no one can answer here",
    )
    .note("it drops what was applied before and is no longer declared")
    .fix(format!("doze sync -y {target}").trim_end().to_owned()))
}

fn cancelled(ctx: &mut Ctx<'_>) -> Done {
    let _ = writeln!(ctx.out, "sync cancelled");
    Done::ok(View::Silent)
}

/// A daemon that cannot say what would change (no `plan` op): an older doze, which sync does not drive.
fn older_daemon() -> Diagnostic {
    Diagnostic::new(
        ids::DAEMON_REFUSED,
        "this stack's daemon is an older doze (it has no plan op); sync does not drive it",
    )
    .fix("doze down && doze up runs the stack on this doze")
}

/// Stops the daemon this sync started, and clears what it left.
pub(crate) fn stop(ctx: &mut Ctx<'_>, stack: &Stack) -> Result<(), Diagnostic> {
    let _lock = stack::lock(ctx, stack)?;
    // Its files are cleared only once it is known stopped: a daemon that is not identified (or not ours to signal) keeps
    // them, and is named, rather than being orphaned by a cleared socket.
    let stopped = match crate::cmd::down::identify(&stack.key) {
        Some(pid) => crate::cmd::down::stop(&stack.key, pid, &mut crate::cmd::down::on(ctx))?,
        None => stack.open(std::time::Duration::from_secs(1))?.is_none(),
    };
    if !stopped {
        return Err(Diagnostic::new(
            ids::DAEMON_REFUSED,
            "the daemon started for this sync could not be stopped",
        )
        .fix("doze down"));
    }
    crate::cmd::down::clear(&crate::cmd::down::leftovers(&stack.key));
    // It was started for a question, and the answer was no.
    if let Ok(Some(_)) = doze_projects::load(stack.key.dir()) {
        let _ = doze_projects::update(stack.key.dir(), doze_projects::Project::ended_by_person);
    }
    Ok(())
}
