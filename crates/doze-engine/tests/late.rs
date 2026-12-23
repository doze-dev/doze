//! A start whose readiness something else owns (a container's, in the containers engine) and that is late: as a state
//! table, and with a real process. Being late stops nothing, whoever waits hears why, and the instance is ready once its
//! owner says so.

mod common;

use common::*;
use doze_engine::lifecycle::{Now, SETTING_UP};
use doze_engine::machine::{Decision, Effect, Machine, Unit};
use doze_engine::ready::{NotReady, Readied, Readiness};
use doze_engine::stack::{BoxFuture, Endpoint};
use doze_engine::{Cause, Engine, Error, PlanCtx, Planned, Planner, Service, State};
use doze_module_proto::msg::run::{Plan, Process};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

const WHY: &str = "not ready within 60 s: port 5432 does not listen";
const IDLE: Duration = Duration::from_secs(120);
const NONE: Duration = Duration::ZERO;

/// Where a machine is when it is fed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum In {
    /// Its start is under way, its processes not registered.
    Booting,
    /// Registered, its start not over.
    Registered,
    Ready,
    Late,
    /// Registered, and stopped by someone before its start was over.
    Cancelled,
    /// Late, and being stopped.
    Stopping,
}
const IN: [In; 6] = [
    In::Booting,
    In::Registered,
    In::Ready,
    In::Late,
    In::Cancelled,
    In::Stopping,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fed {
    Late,
    ReadyAfterAll,
    /// The same said of another unit.
    AnotherReady,
    Ended,
    Stopped,
}
const FED: [Fed; 5] = [
    Fed::Late,
    Fed::ReadyAfterAll,
    Fed::AnotherReady,
    Fed::Ended,
    Fed::Stopped,
];

struct Fixture {
    m: Machine,
    boot: u64,
    generation: u64,
    now: Now,
}

#[allow(clippy::panic, clippy::unwrap_used)] // WHY: test code
fn at(phase: In) -> Fixture {
    let mut m = Machine::new(["pg".to_string()], "doze.hcl", Some(IDLE));
    let now = Now::current();
    let Decision::Start(boot) = m.wake_at("pg", Cause::Connection, now).0 else {
        panic!("not a start");
    };
    let mut f = Fixture {
        m,
        boot,
        generation: 0,
        now,
    };
    if phase == In::Booting {
        return f;
    }
    let unit = Unit {
        pids: vec![7],
        backend: "127.0.0.1:1".into(),
        restart: None,
        supervised: false,
        always_on: false,
        idle_after: None,
    };
    f.generation = f.m.register("pg", boot, unit, now).0;
    match phase {
        In::Ready => {
            assert!(f.m.boot_done("pg", boot, NONE, now).0);
        }
        In::Late | In::Stopping => drop(f.m.boot_late("pg", boot, WHY, NONE, now)),
        _ => {}
    }
    if matches!(phase, In::Cancelled | In::Stopping) {
        let _ = f.m.stop("pg", Cause::Command).unwrap();
    }
    f
}

#[allow(clippy::unwrap_used)] // WHY: test code
fn feed(f: &mut Fixture, fed: Fed) -> Vec<Effect> {
    let (g, now) = (f.generation, f.now);
    match fed {
        Fed::Late => f.m.boot_late("pg", f.boot, WHY, NONE, now),
        Fed::ReadyAfterAll => f.m.late_ready("pg", g, NONE, now),
        Fed::AnotherReady => f.m.late_ready("pg", g + 100, NONE, now),
        Fed::Ended => f.m.exited("pg", g, true, "exited", now),
        Fed::Stopped => f.m.stop("pg", Cause::Command).unwrap(),
    }
}

/// Whether it runs, whether it is late, whether a start is under way.
type Is = (bool, bool, bool);

fn is(f: &Fixture) -> Is {
    let running = f.m.table().state("pg").is_some_and(|s| s.running());
    (running, f.m.table().late("pg").is_some(), f.m.pending("pg"))
}

#[test]
fn every_state_fed_everything_goes_where_the_table_says() {
    const BOOTING: Is = (false, false, true);
    const STARTING: Is = (true, false, true);
    const READY: Is = (true, false, false);
    const LATE: Is = (true, true, false);
    const ENDED: Is = (false, false, false);
    // Registered and cancelled: its start still to say so.
    const LEAVING: Is = (false, false, true);
    // From, fed, to, whether its unit is stopped.
    let table: [(In, Fed, Is, bool); 30] = [
        // Nothing runs: a start is late only of processes that do.
        (In::Booting, Fed::Late, (false, false, false), false),
        (In::Booting, Fed::ReadyAfterAll, BOOTING, false),
        (In::Booting, Fed::AnotherReady, BOOTING, false),
        (In::Booting, Fed::Ended, BOOTING, false),
        (In::Booting, Fed::Stopped, BOOTING, false),
        (In::Registered, Fed::Late, LATE, false),
        (In::Registered, Fed::ReadyAfterAll, STARTING, false),
        (In::Registered, Fed::AnotherReady, STARTING, false),
        (In::Registered, Fed::Ended, LEAVING, false),
        (In::Registered, Fed::Stopped, STARTING, true),
        (In::Ready, Fed::Late, READY, false),
        (In::Ready, Fed::ReadyAfterAll, READY, false),
        (In::Ready, Fed::AnotherReady, READY, false),
        (In::Ready, Fed::Ended, ENDED, false),
        (In::Ready, Fed::Stopped, READY, true),
        (In::Late, Fed::Late, LATE, false),
        (In::Late, Fed::ReadyAfterAll, READY, false),
        (In::Late, Fed::AnotherReady, LATE, false),
        (In::Late, Fed::Ended, ENDED, false),
        (In::Late, Fed::Stopped, LATE, true),
        (In::Cancelled, Fed::Late, READY, false),
        (In::Cancelled, Fed::ReadyAfterAll, STARTING, false),
        (In::Cancelled, Fed::AnotherReady, STARTING, false),
        (In::Cancelled, Fed::Ended, STARTING, false),
        (In::Cancelled, Fed::Stopped, STARTING, false),
        (In::Stopping, Fed::Late, LATE, false),
        (In::Stopping, Fed::ReadyAfterAll, LATE, false),
        (In::Stopping, Fed::AnotherReady, LATE, false),
        (In::Stopping, Fed::Ended, LATE, false),
        (In::Stopping, Fed::Stopped, LATE, false),
    ];
    for from in IN {
        for fed in FED {
            let rows = table.iter().filter(|r| (r.0, r.1) == (from, fed)).count();
            assert_eq!(rows, 1, "{from:?} fed {fed:?}");
        }
    }
    for (from, fed, to, stops) in table {
        let mut f = at(from);
        let fx = feed(&mut f, fed);
        assert_eq!(is(&f), to, "{from:?} fed {fed:?}");
        let stopped = fx.iter().any(|e| matches!(e, Effect::StopUnit { .. }));
        assert_eq!(stopped, stops, "{from:?} fed {fed:?}: {fx:?}");
        // Fed the same again, it stays where it is and asks for nothing.
        let again = feed(&mut f, fed);
        assert_eq!(is(&f), to, "{from:?} fed {fed:?} twice");
        assert!(
            !again
                .iter()
                .any(|e| matches!(e, Effect::StopUnit { .. } | Effect::Journal(_))),
            "{from:?} fed {fed:?} twice: {again:?}"
        );
    }
}

#[test]
fn a_late_one_says_why_and_a_connection_is_let_through() {
    let mut f = at(In::Late);
    let v = f.m.table().get("pg", f.now).unwrap();
    assert_eq!((v.state, v.last_error.as_str()), (State::Idle, WHY));
    assert_eq!(v.restart_count, 0, "no failure in a row");
    let mut wake = |cause: Cause| f.m.wake_at("pg", cause, f.now).0;
    assert_eq!(wake(Cause::Connection), Decision::Running);
    for cause in [Cause::Command, Cause::Dependency("api".into())] {
        assert_eq!(wake(cause), Decision::Refuse(Error::Timeout(WHY.into())));
    }
    let _ = feed(&mut f, Fed::ReadyAfterAll);
    let v = f.m.table().get("pg", f.now).unwrap();
    assert_eq!((v.state, v.last_error.as_str()), (State::Idle, ""));
    assert_eq!(
        f.m.wake_at("pg", Cause::Command, f.now).0,
        Decision::Running
    );
}

/// Idle and unheld, a late one is not put to sleep while it may be setting itself up; once ready, its idle time begins.
#[test]
fn the_idle_rule_leaves_a_late_one_alone_for_its_first_hour() {
    let ms = Duration::from_millis(1);
    let mut f = at(In::Late);
    let (t0, table) = (f.now, f.m.table());
    assert_eq!(table.next_reap(Some(IDLE)), Some(t0.after(SETTING_UP).mono));
    assert!(f.m.reap(t0.after(SETTING_UP - ms)).is_empty());
    let mut late = at(In::Late);
    let then = late.now.after(SETTING_UP);
    assert_eq!(late.m.reap(then).len(), 1, "it does not hold on for good");
    // Ready after half an hour: two minutes of its own from there.
    let ready = t0.after(SETTING_UP / 2);
    let g = f.generation;
    assert_eq!(f.m.late_ready("pg", g, NONE, ready).len(), 1);
    assert!(f.m.reap(ready.after(IDLE - ms)).is_empty());
    assert_eq!(f.m.reap(ready.after(IDLE)).len(), 1);
}

/// A process whose owner says it is late, and later that it is ready.
#[derive(Debug)]
struct Owned {
    ready: watch::Sender<bool>,
}

impl Planner for Owned {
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

    fn readiness(&self) -> Option<&dyn Readiness> {
        Some(self)
    }
}

impl Readiness for Owned {
    fn wait(&self) -> BoxFuture<'_, Result<Readied, NotReady>> {
        Box::pin(async { Err(NotReady::Late(WHY.into())) })
    }

    fn late_ready(&self) -> BoxFuture<'_, ()> {
        let mut ready = self.ready.subscribe();
        Box::pin(async move {
            let _ = ready.wait_for(|r| *r).await;
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_process_runs_on_and_is_ready_when_its_owner_says_so() {
    let d = Dir::new("late");
    let pg = Arc::new(Owned {
        ready: watch::Sender::new(false),
    });
    let e = Engine::builder("t", d.path())
        .service(Service::planned("pg", pg.clone()))
        .build()
        .unwrap();
    let why = e.wake("pg", Cause::Connection).await.unwrap_err();
    assert!(matches!(why, Error::Timeout(_)), "{why:?}");
    assert!(why.to_string().starts_with(&format!("pg {WHY}")), "{why}");
    let v = e.get("pg").unwrap();
    assert!(v.state.running(), "{:?}", v.state);
    assert!(v.last_error.contains(WHY));
    let pid = pid_of(&e, "pg");
    assert!(doze_os::process::tree_alive(pid), "it was not stopped");
    // The next connection is tried, on the same process.
    assert!(e.wake("pg", Cause::Connection).await.is_ok());
    assert!(e.wake("pg", Cause::Command).await.is_err());
    pg.ready.send_replace(true);
    let settled = eventually(Duration::from_secs(5), || {
        e.get("pg").unwrap().last_error.is_empty()
    });
    assert!(settled.await, "ready after all");
    assert!(e.wake("pg", Cause::Command).await.is_ok());
    assert_eq!(pid_of(&e, "pg"), pid);
    e.shutdown().await;
    assert!(all_gone(&[pid]).await);
}
