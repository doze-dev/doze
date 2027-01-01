//! A program that works with nobody connected is not put to sleep in the middle: as a state table, and with a real one.
#![allow(clippy::unwrap_used)]

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod common;

#[cfg(any(target_os = "macos", target_os = "linux"))]
use common::*;
use doze_engine::lifecycle::Now;
use doze_engine::machine::{Decision, Effect, Machine, Unit};
use doze_engine::{Cause, Holder};
use doze_module_proto::msg::health::Condition;
use std::time::Duration;

const IDLE: Duration = Duration::from_secs(120);
const BY: &str = "working (23% CPU) with nobody connected";

/// `api`, ready and idle since the time given, and its run.
#[allow(clippy::panic)] // WHY: test code
fn idle() -> (Machine, u64, Now) {
    let mut m = Machine::new(["api".to_string()], "doze.hcl", Some(IDLE));
    let now = Now::current();
    let Decision::Start(boot) = m.wake_at("api", Cause::Connection, now).0 else {
        panic!("not a start");
    };
    let unit = Unit {
        pids: vec![7],
        backend: "127.0.0.1:1".into(),
        restart: None,
        supervised: true,
        always_on: false,
        idle_after: None,
    };
    let run = m.register("api", boot, unit, now).0;
    assert!(m.boot_done("api", boot, Duration::ZERO, now).0);
    (m, run, now)
}

fn stops(fx: &[Effect]) -> usize {
    let stop = |f: &&Effect| matches!(f, Effect::StopUnit { .. });
    fx.iter().filter(stop).count()
}

#[test]
fn one_that_worked_gets_another_idle_time_and_sleeps_after_one_without_work() {
    let (mut m, run, t0) = idle();
    assert_eq!(m.works("api", run, BY, t0.after(IDLE / 2)), None, "not due");
    assert_eq!(m.holders("api", t0), []);
    assert_eq!(m.works("api", run, BY, t0.after(IDLE)), Some(IDLE));
    assert_eq!(m.holders("api", t0), [Holder::Work(BY.into())]);
    assert_eq!(stops(&m.reap(t0.after(IDLE * 2 - IDLE / 4))), 0);
    assert_eq!(m.next_reap(), Some(t0.after(IDLE * 2).mono));
    // How long it goes on is from the last connection.
    assert_eq!(m.works("api", run, BY, t0.after(IDLE * 2)), Some(IDLE * 2));
    assert_eq!(stops(&m.reap(t0.after(IDLE * 3))), 1, "it did not work");
}

/// Somebody who connects, a stop and another run end it: nothing of it is left, and what it was warned of is taken back.
#[test]
fn a_connection_or_a_stop_ends_it() {
    let warned = |m: &mut Machine, run: u64| {
        let it = Condition::warn("works", "has worked for long");
        let _ = m.report("api", run, "work", vec![it]);
    };
    let conditions = |m: &Machine, now: Now| m.table().get("api", now).unwrap().conditions.len();

    let (mut m, run, t0) = idle();
    let later = t0.after(IDLE);
    assert!(m.works("api", run, BY, later).is_some());
    warned(&mut m, run);
    let _ = m.work_is_over("work");
    assert_eq!(conditions(&m, later), 1, "it still works");
    m.table_mut().acquire("api");
    assert_eq!(m.holders("api", later), [Holder::Connections(1)]);
    let _ = m.work_is_over("work");
    assert_eq!(conditions(&m, later), 0);
    assert_eq!(m.works("api", run, BY, later.after(IDLE)), None, "in use");
    m.table_mut().release("api", later);
    assert_eq!(m.holders("api", later), []);

    let (mut m, run, t0) = idle();
    let later = t0.after(IDLE);
    assert!(m.works("api", run, BY, later).is_some());
    assert_eq!(stops(&m.stop("api", Cause::Command).unwrap()), 1, "at once");
    assert_eq!(m.works("api", run, BY, later.after(IDLE)), None);
    let _ = m.unit_gone("api", run, later);
    assert_eq!(m.holders("api", later), []);
    let (mut m, run, t0) = idle();
    assert_eq!(
        m.works("api", run + 1, BY, t0.after(IDLE)),
        None,
        "another run"
    );
}

/// With the reaper and a real program: it works, and stays up over several idle times, saying so; it stops working, and
/// sleeps. A second time a person puts it to sleep while it works.
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_program_that_computes_is_left_alone_until_it_is_done() {
    use doze_engine::{Engine, State};
    let d = Dir::new("works");
    let busy = d.file("busy");
    let idle = Duration::from_millis(1500);
    let spec = listener(&d, 0).env("BUSY_WHILE", &busy.to_string_lossy());
    let e = Engine::builder("t", d.path())
        .idle_timeout(idle)
        .service(svc("api", spec))
        .build()
        .unwrap();
    let bg = e.background();
    let asleep = || e.get("api").is_some_and(|i| i.state == State::Reaped);
    let works = || {
        let by = |h: &Holder| matches!(h, Holder::Work(by) if by.starts_with("working ("));
        e.holders("api").iter().any(by)
    };

    std::fs::write(&busy, "").unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    assert!(eventually(idle * 4, works).await, "{:?}", e.holders("api"));
    tokio::time::sleep(idle * 3).await;
    assert!(!asleep() && works(), "{:?}", e.get("api"));
    std::fs::remove_file(&busy).unwrap();
    let done = std::time::Instant::now();
    assert!(eventually(idle * 6, asleep).await, "{:?}", e.get("api"));
    assert!(done.elapsed() >= idle / 2);

    std::fs::write(&busy, "").unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    assert!(eventually(idle * 4, works).await);
    e.stop("api", Cause::Command).await.unwrap();
    assert!(asleep());
    drop(bg);
    e.shutdown().await;
}
