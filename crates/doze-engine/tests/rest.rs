//! An idle sleep that somebody else decides, who sees uses that this engine does not (a container's commands, in the
//! containers engine): as a state table, and with a real process.

mod common;

use common::*;
use doze_engine::lifecycle::Now;
use doze_engine::machine::{Decision, Effect, Machine, Unit};
use doze_engine::rest::{InUse, Rest};
use doze_engine::stack::{BoxFuture, Endpoint};
use doze_engine::{Cause, Engine, Holder, PlanCtx, Planned, Planner, Service, State};
use doze_module_proto::msg::run::{Plan, Process};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tokio::sync::watch;

const IDLE: Duration = Duration::from_secs(120);
const BY: &str = "a command run in it has not ended";

/// `pg`, ready and idle since the time given, and its run.
#[allow(clippy::panic)] // WHY: test code
fn idle() -> (Machine, u64, Now) {
    let mut m = Machine::new(["pg".to_string()], "doze.hcl", Some(IDLE));
    let now = Now::current();
    let Decision::Start(boot) = m.wake_at("pg", Cause::Connection, now).0 else {
        panic!("not a start");
    };
    let unit = Unit {
        pids: vec![7],
        backend: "127.0.0.1:1".into(),
        restart: None,
        supervised: false,
        always_on: false,
        idle_after: None,
    };
    let run = m.register("pg", boot, unit, now).0;
    assert!(m.boot_done("pg", boot, Duration::ZERO, now).0);
    (m, run, now)
}

fn stops(fx: &[Effect]) -> usize {
    let stop = |f: &&Effect| matches!(f, Effect::StopUnit { .. });
    fx.iter().filter(stop).count()
}

/// The reaper's tick `after` the start, everything asked of somebody else: how many it stopped, and whom it asks.
fn tick(m: &mut Machine, start: Now, after: Duration) -> (usize, Vec<(String, u64)>) {
    let (fx, asked) = m.reap_or_ask(&|_| true, start.after(after));
    (stops(&fx), asked)
}

#[test]
fn one_that_is_due_is_asked_for_and_not_stopped_until_it_is_answered() {
    let (mut m, run, t0) = idle();
    assert_eq!(tick(&mut m, t0, IDLE / 2), (0, Vec::new()), "not due");
    assert_eq!(tick(&mut m, t0, IDLE), (0, vec![("pg".into(), run)]));
    assert_eq!(tick(&mut m, t0, IDLE * 2), (0, Vec::new()), "asked once");
    assert_eq!(m.next_reap(), None, "no deadline while it is asked");
    // A connection that comes now does not go to a process on its way out.
    let wake = |m: &mut Machine| m.wake_at("pg", Cause::Connection, t0.after(IDLE)).0;
    assert_eq!(wake(&mut m), Decision::Busy);
    let fx = m.rested("pg", run);
    assert_eq!(stops(&fx), 1);
    assert_eq!(wake(&mut m), Decision::Busy, "its process ends");
    let said = m.unit_gone("pg", run, t0.after(IDLE));
    let slept = |f: &Effect| matches!(f, Effect::Journal(e) if e.cause == Cause::Idle);
    assert!(said.iter().any(slept), "{said:?}");
    assert!(matches!(wake(&mut m), Decision::Start(_)));
}

#[test]
fn one_in_use_is_held_awake_until_that_is_over_and_is_then_asked_again() {
    let (mut m, run, t0) = idle();
    let _ = tick(&mut m, t0, IDLE);
    m.not_rested("pg", run, BY);
    let hour = Duration::from_secs(3600);
    assert_eq!(tick(&mut m, t0, hour), (0, Vec::new()), "nobody is asked");
    assert_eq!(m.next_reap(), None, "and nothing is due");
    let now = t0.after(hour);
    assert_eq!(m.holders("pg", now), [Holder::Session(BY.into())]);
    assert_eq!(m.table().get("pg", now).unwrap().idle_since, None);
    let wake = m.wake_at("pg", Cause::Connection, now).0;
    assert_eq!(wake, Decision::Running, "it serves");

    m.use_over("pg", run + 1, now);
    assert!(m.is_used("pg", run), "another run's");
    m.use_over("pg", run, now);
    assert_eq!(m.holders("pg", now), []);
    assert_eq!(tick(&mut m, t0, hour + IDLE / 2).1, []);
    assert_eq!(tick(&mut m, t0, hour + IDLE).1, [("pg".into(), run)]);
}

/// Stopped by a person, or gone by itself, while somebody is asked or it is in use: nothing of that is left for the
/// next run, and an answer that comes late is about nobody.
#[test]
fn a_stop_meanwhile_is_a_stop() {
    for used in [false, true] {
        let (mut m, run, t0) = idle();
        let _ = tick(&mut m, t0, IDLE);
        if used {
            m.not_rested("pg", run, BY);
        }
        assert_eq!(stops(&m.stop("pg", Cause::Command).unwrap()), 1, "{used}");
        assert_eq!(stops(&m.rested("pg", run)), 0, "{used}");
        m.not_rested("pg", run, BY);
        let _ = m.unit_gone("pg", run, t0);
        assert!(!m.is_used("pg", run) && !m.resting("pg"), "{used}");
        let again = m.wake_at("pg", Cause::Command, t0).0;
        assert!(matches!(again, Decision::Start(_)), "{used}: {again:?}");
        assert_eq!(m.holders("pg", t0), [], "{used}");
    }
}

/// A process that is put to sleep only when nobody has a session open in it.
#[derive(Debug)]
struct Elsewhere {
    open: watch::Sender<bool>,
    asked: AtomicU32,
}

impl Planner for Elsewhere {
    fn plan<'a>(&'a self, _ctx: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        let process = Process {
            name: "pg".into(),
            program: HELPER.into(),
            args: vec!["listen".into(), "0".into()],
            env: [("PORT".to_owned(), "0".to_owned())].into(),
            dir: None,
            after: Vec::new(),
            ready: None,
            hooks: Vec::new(),
            stop: None,
            stop_grace_ms: Some(1000),
            notify: false,
        };
        let planned = Planned {
            plan: Plan {
                processes: vec![process],
            },
            endpoint: Endpoint {
                backend: "127.0.0.1:1".into(),
            },
            restart: None,
            supervised: false,
            ready_within: Duration::from_secs(5),
        };
        Box::pin(async { Ok(planned) })
    }

    fn rest(&self) -> Option<&dyn Rest> {
        Some(self)
    }
}

impl Rest for Elsewhere {
    fn rest(&self) -> BoxFuture<'_, Option<InUse>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let mut open = self.open.subscribe();
        Box::pin(async move {
            let used = *open.borrow_and_update();
            used.then(|| InUse {
                by: BY.into(),
                over: Box::pin(async move {
                    let _ = open.wait_for(|open| !open).await;
                }),
            })
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_outlives_the_idle_time_and_the_sleep_comes_after_it() {
    let d = Dir::new("rest");
    let pg = Arc::new(Elsewhere {
        open: watch::Sender::new(true),
        asked: AtomicU32::new(0),
    });
    let idle = Duration::from_millis(300);
    let e = Engine::builder("t", d.path())
        .idle_timeout(idle)
        .service(Service::planned("pg", pg.clone()))
        .build()
        .unwrap();
    let bg = e.background();
    e.wake("pg", Cause::Connection).await.unwrap();
    let held = || e.holders("pg") == [Holder::Session(BY.into())];
    assert!(eventually(Duration::from_secs(5), held).await);
    let before = settled_wakes(&e).await;
    tokio::time::sleep(idle * 5).await;
    assert!(e.get("pg").unwrap().state.running());
    assert_eq!(pg.asked.load(Ordering::SeqCst), 1, "asked once, not polled");
    let woken = e.background_wakes() - before;
    assert!(woken <= 2, "{woken} background wakes while held");

    let over = std::time::Instant::now();
    let _ = pg.open.send(false);
    let asleep = || e.get("pg").is_some_and(|i| i.state == State::Reaped);
    assert!(eventually(Duration::from_secs(5), asleep).await);
    assert!(over.elapsed() >= idle, "its idle time began at the end");
    drop(bg);
    e.shutdown().await;
}
