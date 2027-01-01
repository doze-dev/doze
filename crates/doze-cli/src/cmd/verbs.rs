//! The verbs on one service at a time (Go cmd/doze/verbs.go): `wake` (`boot`), `sleep` (`reap`), `restart`, `off`,
//! `on` (`reset` is `reset.rs`). Each asks the daemon, one service after another, and says what happened to each as it happens; the
//! first that fails stops the run, and Ctrl-C stops it with exit 130 ([`crate::cmd::ask`]). A name given twice is
//! acted on once. Every one takes `--dry-run`: the plan, from the daemon's snapshot, and nothing asked
//! ([`crate::cmd::dry`]).
//!
//! `wake`, `restart` and `reset` (and `pin`, `task <name>`) start the daemon when it is not running, as Go's did
//! (`startDaemon`), under the stack lock and said on stderr ([`Looked`]); a dry run with doze stopped plans from
//! doze.hcl, the daemon's start first, and starts nothing. `sleep`, `off` and `on` do not start it (Go's did not).

use crate::cli::args::{Names, SomeNames};
use crate::cmd::ask::{Asker, Stop};
use crate::cmd::crossed::{self, Before};
use crate::cmd::progress::Boot;
use crate::cmd::ready::Ready;
use crate::cmd::report::Report;
use crate::cmd::{down, dry, runs_on, stopped};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode, Outcome};
use crate::shared;
use crate::stack::{self, BootLock, Stack};
use crate::view::View;
use doze_containers_cli::SharedAct;
use doze_control::{Connection, Snapshot, Verb};
use std::time::{Duration, Instant};

/// `doze wake [name…]`: starts each with what it needs, needs first (Go `bootClosure`), and waits until each is
/// ready. With no name, every service doze.hcl does not turn off, and no task that is run by hand.
pub(crate) fn wake(ctx: &mut Ctx<'_>, mode: &Mode, a: &Names) -> Outcome {
    let asked = stack::unique(&a.names);
    let looked = Looked::new(ctx, mode, &asked)?;
    let snap = looked.snap.clone();
    let by_hand = if asked.is_empty() {
        by_hand(&looked)
    } else {
        Vec::new()
    };
    let mut targets = stack::targets(&snap, &asked)?;
    targets.retain(|n| !by_hand.contains(n));
    if targets.is_empty() {
        return Err(Diagnostic::new(
            ids::NOTHING_TO_DO,
            "nothing to wake: the stack declares no services",
        )
        .fix(stack::ADD_ONE));
    }
    let closure: Vec<String> = dry::wake_order(&snap, &targets)
        .into_iter()
        .filter(|n| !by_hand.iter().any(|b| b == n))
        .map(str::to_owned)
        .collect();
    if a.dry.dry_run {
        let plan = dry::wake_as(
            "doze wake",
            &snap,
            &closure,
            (&targets, &asked),
            looked.starts(),
        );
        return Ok(Done::ok(View::Plan(plan)));
    }
    let (stack, ask) = looked.connect(ctx, mode, "doze wake")?;
    timed(ctx, mode, (&stack, &ask), Verb::Wake, &closure, &|_| {
        ("awake", "awake")
    })
}

/// The tasks that only a person runs, by `doze task`: everything does not mean them, as for `up`. What a running daemon
/// says of a task does not tell them apart, so doze.hcl does; one that no longer reads leaves every task out, for a task
/// may be the one that empties the database.
fn by_hand(looked: &Looked) -> Vec<String> {
    match looked.stack.loader.shape(&looked.stack.project) {
        Ok(cfg) => crate::cmd::remember::by_hand(&cfg),
        Err(_) => stack::declared(&looked.snap)
            .filter(|v| v.kind == "task")
            .map(|v| v.name.clone())
            .collect(),
    }
}

/// `doze restart <name…>`.
pub(crate) fn restart(ctx: &mut Ctx<'_>, mode: &Mode, a: &SomeNames) -> Outcome {
    let names = stack::unique(&a.names);
    let looked = Looked::new(ctx, mode, &names)?;
    shared::not_for_one(&looked.snap.instances, &names, SharedAct::Restart)?;
    if a.dry.dry_run {
        let plan = dry::restart(&looked.snap, &names);
        return Ok(Done::ok(View::Plan(looked.planned(plan))));
    }
    looked.says_what_is_cut(ctx, &names);
    let (stack, ask) = looked.connect(ctx, mode, "doze restart")?;
    let what = |_: &str| ("restarted", "restarted");
    timed(ctx, mode, (&stack, &ask), Verb::Restart, &names, &what)
}

/// Runs a verb that starts something on each target, with how long each took to be ready (from the journal, on a
/// connection of its own so a busy journal never holds the verb's answer up). `label` gives each target's state and
/// line (`up` says a task is done).
pub(crate) fn timed(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    (stack, ask): (&Stack, &Asker),
    verb: Verb,
    targets: &[String],
    label: &dyn Fn(&str) -> (&'static str, &'static str),
) -> Outcome {
    timed_under(ctx, mode, (stack, ask, None), verb, targets, label)
}

/// [`timed`], under the stack's lock.
pub(crate) fn timed_under(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    (stack, ask, mut lock): (&Stack, &Asker, Option<&mut BootLock>),
    verb: Verb,
    targets: &[String],
    label: &dyn Fn(&str) -> (&'static str, &'static str),
) -> Outcome {
    let mut r = Report::new(mode);
    let mut stack_is = None;
    let mut ready = Ready::watch(stack);
    // `up` says each boot as it goes (Go `bootOne`); the others say only the result.
    let log = (verb == Verb::Up).then(|| (stack.run_dir().log_file(), ctx.term.stderr));
    for (at, name) in targets.iter().enumerate() {
        if r.refused.keeps(name, ask, &mut stack_is) {
            continue;
        }
        let start = Instant::now();
        let asked = match &log {
            Some(log) => {
                let mut boot = Boot::begin(ctx.err, mode.err(), log.clone(), name);
                if label(name).0 == "done" {
                    boot.is_task(name);
                }
                let asked = ask.verb_while(verb, name, &mut |image| {
                    if let Some(lock) = &mut lock {
                        lock.is_waiting(image.is_some());
                    }
                    boot.poll(ctx.err, image);
                });
                boot.end(ctx.err);
                asked
            }
            None => ask.verb_told(ctx.err, verb, name),
        };
        if let Err(stop) = asked {
            // Only a person can say what becomes of that one; the others do not wait for it.
            if let (Verb::Up, Stop::Failed(e)) = (verb, &stop)
                && r.refused.takes(name, e)
            {
                r.stopped(name, &stop);
                continue;
            }
            ready.stop();
            let d = r.stopped(name, &stop);
            let rest = targets.get(at + 1..).unwrap_or_default();
            let (d, rest) = match verb {
                Verb::Up => unreachable_too(ask.conn.snapshot().ok(), d, rest),
                _ => (d, rest.to_vec()),
            };
            let d = match not_tried(&rest) {
                Some(rest) => d.note(rest),
                None => d,
            };
            let problem = Some(r.refused.noted(d));
            return Ok(Done {
                view: View::Verbs(r),
                problem,
            });
        }
        let took = ready.of(name, start.elapsed());
        let (state, line) = label(name);
        r.ok(ctx.out, name, state, line, took);
        r.but(ctx.out, ready.wrong(name));
    }
    ready.stop();
    let problem = r.refused.said();
    Ok(Done {
        view: View::Verbs(r),
        problem,
    })
}

/// `d` with each of `rest` whose address something else has too, so that all are mended at once; and the others.
fn unreachable_too(
    snap: Option<Snapshot>,
    d: Diagnostic,
    rest: &[String],
) -> (Diagnostic, Vec<String>) {
    let all = snap.map(|s| s.instances).unwrap_or_default();
    let why = |name: &String| {
        let v = all.iter().find(|v| v.name == *name)?;
        (!v.unreachable.is_empty()).then(|| format!("{name}: {}", v.unreachable))
    };
    let d = rest.iter().filter_map(why).fold(d, Diagnostic::note);
    let others = rest.iter().filter(|n| why(n).is_none());
    (d, others.cloned().collect())
}

/// What a run that stopped at a failure did not get to: `gateway and web were not tried`.
fn not_tried(rest: &[String]) -> Option<String> {
    let (last, before) = rest.split_last()?;
    Some(match before {
        [] => format!("{last} was not tried"),
        some => format!("{} and {last} were not tried", some.join(", ")),
    })
}

/// `doze sleep [name…]`: with no name, everything awake; the daemon keeps running.
pub(crate) fn sleep(ctx: &mut Ctx<'_>, mode: &Mode, a: &Names) -> Outcome {
    let names = stack::unique(&a.names);
    let looked = Looked::new(ctx, mode, &names)?;
    shared::not_for_one(&looked.snap.instances, &names, SharedAct::Sleep)?;
    if !a.dry.dry_run {
        looked.says_what_is_cut(ctx, &names);
    }
    let Looked { stack, conn, snap } = looked;
    let Some(conn) = conn else {
        let cfg = stack.loader.shape(&stack.project)?;
        if let Some(why) = runs_on::why(&stopped::left(&stack, &cfg), &names) {
            return Err(why);
        }
        // Nothing of the project runs, so nothing of it is awake: done, with no results.
        let r = Report::new(mode);
        r.say(
            ctx.out,
            &mode
                .out()
                .dim("nothing is awake (the daemon is not running)"),
        );
        return Ok(Done::ok(View::Verbs(r)));
    };
    if a.dry.dry_run {
        return Ok(Done::ok(View::Plan(dry::sleep(&snap, &names))));
    }
    let ask = Asker::new(conn, ctx, mode);
    let mut r = Report::new(mode);
    if !names.is_empty() {
        return each(ctx, &ask, r, Verb::Sleep, &names, ("asleep", "asleep"));
    }
    if let Err(stop) = ask.verb_told(ctx.err, Verb::Sleep, "") {
        let d = r.stopped("everything", &stop);
        return Ok(Done {
            view: View::Verbs(r),
            problem: Some(d),
        });
    }
    for v in stack::declared(&snap).filter(|v| crate::cmd::status::awake(&v.state)) {
        r.quiet(&v.name, "asleep");
    }
    r.say(
        ctx.out,
        &format!("{} everything is asleep", mode.out().ok("✓")),
    );
    let names: Vec<String> = stack::declared(&snap)
        .filter(|v| !v.shared.is_empty())
        .map(|v| v.shared.clone())
        .collect();
    // What was awake and does not come back with the others.
    let words = doze_control::words::snapshot(Duration::ZERO, &snap.instances);
    let hand: Vec<&str> = (doze_display::by_hand(&words).into_iter())
        .filter(|n| dry::find(&snap, n).is_some_and(|v| crate::cmd::status::awake(&v.state)))
        .collect();
    if let Some(line) = doze_display::wake_by_hand(&hand) {
        r.say(ctx.out, &format!("  {line}"));
    }
    if let Some(left) = shared::left(&stack::unique(&names)) {
        r.say(ctx.out, &format!("  {}", mode.out().dim(&left)));
    }
    Ok(Done::ok(View::Verbs(r)))
}

/// `doze off <name…>` and `doze on <name…>`.
pub(crate) fn on_off(ctx: &mut Ctx<'_>, mode: &Mode, a: &SomeNames, off: bool) -> Outcome {
    let what = if off { "doze off" } else { "doze on" };
    let names = stack::unique(&a.names);
    let looked = Looked::new(ctx, mode, &names)?;
    if off && !a.dry.dry_run {
        looked.says_what_is_cut(ctx, &names);
    }
    let Looked { conn, snap, .. } = looked;
    let act = if off { SharedAct::Off } else { SharedAct::On };
    shared::not_for_one(&snap.instances, &names, act)?;
    let ask = Asker::new(conn.ok_or_else(|| stack::down(what))?, ctx, mode);
    if a.dry.dry_run {
        return Ok(Done::ok(View::Plan(dry::on_off(&snap, &names, off))));
    }
    let r = Report::new(mode);
    let (verb, state) = if off {
        (Verb::Off, "off")
    } else {
        (Verb::On, "on")
    };
    each(ctx, &ask, r, verb, &names, (state, state))
}

/// Runs a verb on each name in turn, a line for each.
fn each(
    ctx: &mut Ctx<'_>,
    ask: &Asker,
    mut r: Report,
    verb: Verb,
    names: &[String],
    (state, line): (&str, &str),
) -> Outcome {
    for name in names {
        if let Err(stop) = ask.verb_told(ctx.err, verb, name) {
            let d = r.stopped(name, &stop);
            return Ok(Done {
                view: View::Verbs(r),
                problem: Some(d),
            });
        }
        r.ok(ctx.out, name, state, line, Duration::ZERO);
    }
    Ok(Done::ok(View::Verbs(r)))
}

/// A stack looked at for a verb that starts its daemon when it is down (Go `startDaemon`): the names checked against
/// the running stack, or with doze stopped against doze.hcl (exit 4, a broken config exit 5), and the snapshot, which
/// with doze stopped is doze.hcl's instances, all asleep. Nothing is started until [`Looked::connect`], so a dry run
/// and a declined question start nothing.
pub(crate) struct Looked {
    pub(crate) stack: Stack,
    /// `None` while no daemon runs the stack.
    pub(crate) conn: Option<Connection>,
    pub(crate) snap: Snapshot,
}

impl Looked {
    /// [`crate::cmd::unfinished::says_what_is_cut`], when a daemon runs the stack.
    fn says_what_is_cut(&self, ctx: &mut Ctx<'_>, names: &[String]) {
        if self.conn.is_some()
            && let Ok(cfg) = self.stack.loader.shape(&self.stack.project)
        {
            crate::cmd::unfinished::says_what_is_cut(ctx, Some(&cfg), Some(&self.snap), names);
        }
    }

    pub(crate) fn new(ctx: &Ctx<'_>, mode: &Mode, names: &[String]) -> Result<Looked, Diagnostic> {
        let stack = Stack::find(ctx, mode)?;
        let before = Before::of(&stack.key);
        let conn = down::open_unless_stopping(&stack, mode.timeout)?;
        if conn.is_none() && before.was_stopped() {
            return Err(crossed::stopped());
        }
        let snap = match &conn {
            Some(c) => {
                let snap = stack::snapshot(c)?;
                stack::check_names(&snap, names)?;
                snap
            }
            None => {
                stack::check_offline(&stack, names)?;
                let cfg = stack.loader.shape(&stack.project)?;
                Snapshot {
                    instances: crate::cmd::declared::views(&cfg),
                    ..Snapshot::default()
                }
            }
        };
        Ok(Looked { stack, conn, snap })
    }

    /// Whether running the verb would start the daemon first.
    pub(crate) fn starts(&self) -> bool {
        self.conn.is_none()
    }

    /// `plan`, with the daemon's start in front when the run would start it.
    pub(crate) fn planned(&self, plan: crate::plan::Plan) -> crate::plan::Plan {
        if self.starts() {
            dry::after_start(plan)
        } else {
            plan
        }
    }

    /// The stack and a connection to its daemon that watches for Ctrl-C, the daemon started when it is down.
    pub(crate) fn connect(
        self,
        ctx: &mut Ctx<'_>,
        mode: &Mode,
        what: &str,
    ) -> Result<(Stack, Asker), Diagnostic> {
        let conn = match self.conn {
            // It may still answer, and does nothing for anybody any more.
            Some(_) if down::is_stopping(&self.stack.key).is_some() => {
                return Err(crossed::stopped());
            }
            Some(c) => c,
            None => crate::cmd::up::start_for(ctx, mode, &self.stack, what)?,
        };
        Ok((self.stack, Asker::new(conn, ctx, mode)))
    }
}

#[cfg(test)]
mod tests {
    use super::{not_tried, unreachable_too};
    use crate::diag::{Diagnostic, ids};
    use doze_control::{InstanceView, Snapshot};

    #[test]
    fn every_taken_port_is_said_with_the_first_failure() {
        let v = |name: &str, unreachable: &str| InstanceView {
            name: name.into(),
            unreachable: unreachable.into(),
            ..InstanceView::default()
        };
        let snap = Snapshot {
            instances: vec![
                v("cache", "127.0.0.1:6379 is held by node (pid 7)"),
                v("web", ""),
            ],
            ..Snapshot::default()
        };
        let rest = ["cache".to_owned(), "web".to_owned()];
        let d = || Diagnostic::new(ids::DAEMON_REFUSED, "notes: 127.0.0.1:8080 is held by x");
        let (said, others) = unreachable_too(Some(snap), d(), &rest);
        assert_eq!(
            said.notes,
            ["cache: 127.0.0.1:6379 is held by node (pid 7)"]
        );
        assert_eq!(others, ["web"]);
        // A daemon that does not answer any more.
        assert_eq!(unreachable_too(None, d(), &rest).1, rest);
    }

    #[test]
    fn a_run_that_stops_says_what_it_did_not_get_to() {
        let names = |n: &[&str]| n.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert_eq!(not_tried(&[]), None);
        let said = |n: &[&str]| not_tried(&names(n)).unwrap_or_default();
        assert_eq!(said(&["web"]), "web was not tried");
        assert_eq!(said(&["a", "b", "c"]), "a, b and c were not tried");
    }
}
