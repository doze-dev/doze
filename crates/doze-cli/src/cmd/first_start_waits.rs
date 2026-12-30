//! A first start that is at work is not cut by a restart that nobody asked for: `doze up` restarts the daemon when doze.hcl
//! changed, and `doze update` to put the new doze in its place. Cut there, a database is left half made, and its next start
//! has to ask what becomes of it (`doze_daemon::container::unfinished`). So `up` waits, and says for what and how to go on;
//! `update` leaves the stack on the old doze. Who stops something themselves is warned, and not held up
//! (`unfinished::says_what_is_cut`).
//!
//! | In its first start, as its daemon says                      | its block is as it was | its block changed      |
//! |-------------------------------------------------------------|------------------------|------------------------|
//! | at work, or nobody can tell                                 | waited for             | waited for             |
//! | at work for want of its port, which the block corrects      |                        | goes on: it is finished |
//! | its time is over, and it may be whole                       | waited for             | goes on, with the warning |

use crate::cmd::drift::Drift;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::Mode;
use doze_config::Config;
use doze_control::{Connection, DataView, InstanceView, Op, Request, Snapshot};
use doze_os::interrupt::Interrupt;
use std::time::{Duration, Instant};

/// How often it is looked whether they are over, and the interrupt between two looks.
const LOOKS: Duration = Duration::from_secs(1);
const STEP: Duration = Duration::from_millis(100);
/// How often it is said again what is waited for.
const SAY_AGAIN: Duration = Duration::from_secs(10);

/// One whose first start would be cut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cut {
    pub(crate) name: String,
    /// What it is at, in words.
    pub(crate) why: String,
}

/// Those that a restart of the daemon for `drift` would cut, and that are to be waited for.
pub(crate) fn cut_by_a_restart(
    conn: &Connection,
    cfg: &Config,
    snap: Option<&Snapshot>,
    drift: &Drift,
) -> Vec<Cut> {
    let Some(snap) = snap else {
        return Vec::new();
    };
    let mut all = in_first_start(conn, snap);
    if all.is_empty() {
        return Vec::new();
    }
    let open = doze_daemon::container::setting_up(cfg);
    all.retain(|f| {
        let is_finished = cfg.instance(&f.name).is_some() && !open.contains(&f.name);
        is_waited_for(f.at_work, drift.is_changed(&f.name), is_finished)
    });
    words(all, snap)
}

/// `changed`: its own block; `is_finished`: with that block it counts as finished. Waiting for one whose block is mended would
/// be for nothing.
fn is_waited_for(at_work: bool, changed: bool, is_finished: bool) -> bool {
    !changed || at_work && !is_finished
}

/// Those that a stop of the daemon would cut.
pub(crate) fn cut_by_a_stop(conn: &Connection, snap: &Snapshot) -> Vec<Cut> {
    words(in_first_start(conn, snap), snap)
}

/// One in its first start.
struct First {
    name: String,
    /// `false`: its time is over, and what it made may be whole.
    at_work: bool,
}

fn in_first_start(conn: &Connection, snap: &Snapshot) -> Vec<First> {
    let runs = |v: &&InstanceView| {
        let up = crate::cmd::status::awake(&v.state) || v.state == "booting";
        up && v.shared.is_empty() && v.kind == "container"
    };
    let names: Vec<String> = snap.instances.iter().filter(runs).map(name_of).collect();
    if names.is_empty() {
        return Vec::new();
    }
    let ask = Request {
        names,
        ..Request::op(Op::Data)
    };
    // An older daemon does not know the question, and notes no first start.
    let all = conn.call(ask).map(|r| r.data).unwrap_or_default();
    let first = |d: DataView| {
        let is = d.sets_up || !d.unfinished.is_empty();
        is.then_some(First {
            at_work: d.sets_up,
            name: d.name,
        })
    };
    all.into_iter().filter_map(first).collect()
}

fn name_of(v: &InstanceView) -> String {
    v.name.clone()
}

fn words(all: Vec<First>, snap: &Snapshot) -> Vec<Cut> {
    let why = |f: &First| {
        let v = snap.instances.iter().find(|v| v.name == f.name);
        let said = v.and_then(|v| v.checks.first().map(|c| c.name.clone()));
        let late = v.and_then(|v| v.last_error.lines().next().map(str::to_owned));
        let late = late.filter(|l| !l.is_empty());
        said.or(late)
            .unwrap_or_else(|| "it is not ready yet".into())
    };
    all.into_iter()
        .map(|f| Cut {
            why: why(&f),
            name: f.name,
        })
        .collect()
}

/// The wait of one `up`.
#[derive(Debug, Default)]
pub(crate) struct Waits {
    /// Ctrl-C, from the first wait on.
    interrupt: Option<Interrupt>,
    since: Option<Instant>,
    said: Option<Instant>,
    last: Vec<Cut>,
}

impl Waits {
    /// Waits a moment for `all`, which a restart for `why` would cut, and says so now and then.
    ///
    /// # Errors
    /// Ctrl-C came: nothing was changed.
    pub(crate) fn a_moment(
        &mut self,
        ctx: &mut Ctx<'_>,
        mode: &Mode,
        why: &str,
        all: &[Cut],
    ) -> Result<(), Diagnostic> {
        let since = *self.since.get_or_insert_with(Instant::now);
        if self.last.is_empty() {
            for line in first_said(why, all) {
                let _ = writeln!(ctx.err, "{line}");
            }
            self.said = Some(Instant::now());
        } else if !mode.quiet
            && (self.last != all || self.said.is_none_or(|at| at.elapsed() >= SAY_AGAIN))
        {
            let line = said_again(all, since.elapsed());
            let _ = writeln!(ctx.err, "  {}", mode.err().dim(&line));
            self.said = Some(Instant::now());
        }
        let _ = ctx.err.flush();
        self.last = all.to_vec();
        let interrupt = self
            .interrupt
            .get_or_insert_with(|| ctx.host.watch_interrupt());
        let until = Instant::now() + LOOKS;
        while Instant::now() < until {
            if interrupt.raised() {
                return Err(Diagnostic::new(ids::INTERRUPTED, "interrupted")
                    .note("nothing was stopped or changed: the stack runs on, with doze.hcl as it was when it started")
                    .fix("doze up, when the first start is over"));
            }
            std::thread::sleep(STEP);
        }
        Ok(())
    }
}

/// What is waited for, and each way on.
fn first_said(why: &str, all: &[Cut]) -> Vec<String> {
    let names: Vec<&str> = all.iter().map(|c| c.name.as_str()).collect();
    let (them, them_all) = (names.join(" and "), names.join(" "));
    let mut out = vec![format!(
        "the daemon has to start again ({why}), and that would cut the first start of {them}: waiting for it"
    )];
    out.extend(all.iter().map(|c| format!("  {}: {}", c.name, c.why)));
    out.push("  Ctrl-C leaves everything as it is, and `doze up` later does the same again".into());
    out.push(format!(
        "  if `doze logs` shows that it is done all the same: doze up --as-is {them_all}"
    ));
    out.push(format!(
        "  to cut it, and be asked about its data at the next start: doze sleep {them_all}, or doze down --now"
    ));
    out
}

fn said_again(all: &[Cut], so_far: Duration) -> String {
    let each: Vec<String> = all
        .iter()
        .map(|c| format!("{} ({})", c.name, c.why))
        .collect();
    format!(
        "still waiting for the first start of {} · {}s so far",
        each.join(" and "),
        so_far.as_secs()
    )
}

#[cfg(all(test, unix))]
#[path = "first_start_waits_tests.rs"]
mod tests;
