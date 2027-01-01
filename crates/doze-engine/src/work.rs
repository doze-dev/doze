//! An app that works with nobody connected: it answered `202 accepted` and does what it accepted, or a thread of it
//! computes. The connections do not show that, so when its idle time is up its CPU time is looked at, and one that used
//! clearly more than an idle program does is not stopped in the middle. Its idle time begins again, and at the end of
//! that it is looked at again.
//!
//! No timer is set for this. The CPU time is read twice: when the last connection ends (once a second at most, however
//! many end), and when the idle time is up. It is that of the program and all it started, with those that have ended.
//! Where the system does not say it (Windows), an app sleeps by its connections alone.
//!
//! Only programs that doze runs from a command are looked at. A module says itself what it does, and a container is
//! asked about in the engine that runs it ([`crate::rest`]).

use crate::engine::{Core, Engine};
use crate::lifecycle::Now;
use crate::stack::Kind;
use doze_module_proto::msg::health::Condition;
use std::time::{Duration, Instant};

/// The share of one core, in percent, from which on a program works. Idle ones that were measured (docs/lifecycle.md)
/// use less: a development server that looks at its files on a timer, a runtime that collects its garbage.
const WORKS: f64 = 5.0;

/// The least time between two readings of one program when its connections end.
const APART: Duration = Duration::from_secs(1);

/// Working for so long with nobody connected, it is said as a warning: it may be stuck.
const LONG: Duration = Duration::from_secs(60 * 60);

/// Whose report the warning is, and its name.
const FROM: &str = "work";
const LONG_ID: &str = "works_with_nobody_connected";

/// The CPU time of one instance's run, as it was read when its idle time began.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Reading {
    run: u64,
    /// The idle time it was read for, by its end.
    until: Instant,
    at: Instant,
    cpu: Duration,
}

/// One whose idle time runs, or is over.
struct Resting {
    name: String,
    run: u64,
    pid: u32,
    /// When it is over.
    until: Instant,
}

/// What a program that used `cpu` in `wall` is said to do, if it works.
fn said(cpu: Duration, wall: Duration) -> Option<String> {
    if wall.is_zero() {
        return None;
    }
    let share = cpu.as_secs_f64() / wall.as_secs_f64() * 100.0;
    (share >= WORKS).then(|| format!("working ({share:.0}% CPU) with nobody connected"))
}

/// The programs doze runs from a command whose idle time runs.
fn resting(e: &Engine) -> Vec<Resting> {
    let stack = e.stack();
    let ours = |name: &str| {
        stack
            .service(name)
            .is_some_and(|s| matches!(s.kind, Kind::Process(_)))
    };
    e.update(|c| {
        let mut out = c.m.resting_until();
        out.retain(|(name, ..)| ours(name));
        let one = |(name, run, pid, until)| Resting {
            name,
            run,
            pid,
            until,
        };
        out.into_iter().map(one).collect()
    })
}

/// The CPU time of each, read off the runtime's own threads. One that cannot be read is left out.
async fn read(of: Vec<Resting>) -> Vec<(Resting, Duration)> {
    let read = move || {
        let one = |r: Resting| doze_os::meters::spent(r.pid).map(|cpu| (r, cpu));
        of.into_iter().filter_map(one).collect()
    };
    doze_os::task::blocking(read).await.unwrap_or_default()
}

fn keep(c: &mut Core, r: &Resting, until: Instant, cpu: Duration) {
    if let Some(live) = c.live.get_mut(&r.name) {
        live.reading = Some(Reading {
            run: r.run,
            until,
            at: Instant::now(),
            cpu,
        });
    }
}

/// Reads those whose idle time has begun since the last call; what no longer works does not say so any more.
pub(crate) async fn begun(e: &Engine) {
    let mut new = resting(e);
    e.update(|c| {
        new.retain(|r| {
            let last = c.live.get(&r.name).and_then(|l| l.reading);
            last.is_none_or(|l| l.run != r.run || (l.until != r.until && l.at.elapsed() >= APART))
        });
    });
    if !new.is_empty() {
        let read = read(new).await;
        e.update(|c| {
            for (r, cpu) in &read {
                keep(c, r, r.until, *cpu);
            }
        });
    }
    let fx = e.update(|c| c.m.work_is_over(FROM));
    e.run(fx);
}

/// Looks at those whose idle time is up: each that worked in it is given another.
pub(crate) async fn go_on(e: &Engine) {
    let mut due = resting(e);
    let now = Instant::now();
    due.retain(|r| r.until <= now);
    if due.is_empty() {
        return;
    }
    for (r, cpu) in read(due).await {
        let fx = e.update(|c| {
            let last = c.live.get(&r.name).and_then(|l| l.reading);
            let Some(last) = last.filter(|l| l.run == r.run) else {
                return Vec::new();
            };
            let used = cpu.saturating_sub(last.cpu);
            let Some(by) = said(used, last.at.elapsed()) else {
                return Vec::new();
            };
            let Some(long) = c.m.works(&r.name, r.run, &by, Now::current()) else {
                return Vec::new();
            };
            tracing::info!("\"{}\" stays awake: {by}", r.name);
            // The next idle time is compared with now.
            let next = c.m.resting_until();
            let until = next.iter().find(|(name, ..)| *name == r.name);
            keep(c, &r, until.map_or(r.until, |(.., at)| *at), cpu);
            if long < LONG {
                return Vec::new();
            }
            c.m.report(&r.name, r.run, FROM, vec![too_long(&r.name)])
        });
        e.run(fx);
    }
}

fn too_long(name: &str) -> Condition {
    let title = "has worked for more than an hour with nobody connected";
    Condition {
        detail: format!(
            "doze does not put a program to sleep that uses the CPU. If this one is stuck, doze sleep {name} stops it; if it \
             is to run all the time, sleep = \"never\" in its block says so."
        ),
        ..Condition::warn(LONG_ID, title)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_works_from_a_share_of_a_core_on() {
        let s = Duration::from_secs;
        assert_eq!(said(s(1), s(120)), None);
        assert_eq!(said(Duration::from_millis(5900), s(120)), None);
        assert_eq!(
            said(s(28), s(120)).as_deref(),
            Some("working (23% CPU) with nobody connected")
        );
        assert_eq!(
            said(s(480), s(120)).as_deref(),
            Some("working (400% CPU) with nobody connected")
        );
        assert_eq!(said(s(1), Duration::ZERO), None);
    }
}
