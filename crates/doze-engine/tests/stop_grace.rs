//! A module declares how long each process gets to stop (`Process::stop_grace_ms`, module protocol 2.3): a data store
//! that writes its data on the way out is given that long, not the 8 s an app gets, and one that never exits is still
//! killed at the end of it, and that is said. The 2026-11-28 larder valkey was killed at 8 s and lost its snapshot.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)] // test code

mod common;

use common::*;
use doze_engine::exec::{self, Grace, MAX_STOP_GRACE, STOP_GRACE, Why};
use doze_engine::logs::RunLog;
use doze_engine::supervise::Handle;
use doze_module_proto::msg::run::{Plan, Process, Ready};
use std::time::Duration;

/// The helper ignoring SIGTERM, ready once its handlers are in; `grace_ms` as its plan declares.
fn stubborn(name: &str, grace_ms: Option<u32>) -> Process {
    Process {
        name: name.into(),
        program: HELPER.into(),
        args: vec!["ignore".into()],
        env: Default::default(),
        dir: None,
        after: vec![],
        ready: Some(Ready::LogLine("ignoring stop requests".into())),
        hooks: vec![],
        stop: None,
        stop_grace_ms: grace_ms,
    }
}

fn graces(killed: &[exec::Killed]) -> Vec<(String, Duration)> {
    killed
        .iter()
        .map(|k| match k.why {
            Why::Grace(d) => (k.name.clone(), d),
            other => panic!("{} was killed for {other:?}, not at its grace", k.name),
        })
        .collect()
}

/// Within a second of `want`: the clock is paused, so only the runtime's own looks (milliseconds) add to it.
fn about(got: Duration, want: Duration) -> bool {
    got >= want && got < want + Duration::from_secs(1)
}

/// Starts one stubborn process declaring `grace_ms` (a unit and a log of its own: each waits for its own line), stops
/// it with `grace` on a paused clock, and returns how long it was given before the kill and what the kill says. It
/// goes through the supervisor's stop, as the engine's.
async fn killed_after(name: &str, grace_ms: Option<u32>, grace: Grace) -> (Duration, String) {
    let d = Dir::new(name);
    let log = RunLog::open(&d.path().join("run"), name).unwrap();
    let plan = Plan {
        processes: vec![stubborn(name, grace_ms)],
    };
    let unit = exec::start(&plan, &log, Duration::from_secs(30), None)
        .await
        .unwrap();
    let pids = unit.pids();
    let handle = Handle::supervise(unit);
    tokio::time::pause();
    let killed = handle.stop(Duration::ZERO, grace).await;
    tokio::time::resume();
    assert!(all_gone(&pids).await, "left running: {pids:?}");
    let g = graces(&killed);
    assert_eq!(g.len(), 1, "{g:?}");
    (g[0].1, killed[0].words())
}

/// A data store's declared grace (20 s here) is given in full, not the 8 s an app gets; one that never exits is killed
/// at its end, and the kill says how long it had (the daemon's log and the journal carry these words).
#[tokio::test(flavor = "current_thread")]
async fn a_declared_grace_is_given_and_a_stuck_store_is_killed_at_its_end() {
    let (given, words) = killed_after("store", Some(20_000), Grace::Declared).await;
    assert!(about(given, Duration::from_secs(20)), "{given:?}");
    assert!(
        words.starts_with("\"store\" did not exit within 20.")
            && words.ends_with("s of being asked to stop; it was killed (SIGKILL)"),
        "{words}"
    );
}

/// A process that declares nothing (an app, an older module) gets the default.
#[tokio::test(flavor = "current_thread")]
async fn no_declared_grace_is_the_default() {
    let (given, _) = killed_after("app", None, Grace::Declared).await;
    assert!(about(given, STOP_GRACE), "{given:?}");
}

/// A declared grace is held to [`MAX_STOP_GRACE`]: a stop outside the shutdown has no deadline of its own.
#[tokio::test(flavor = "current_thread")]
async fn a_declared_grace_is_held_to_the_most() {
    let (given, _) = killed_after("greedy", Some(3_600_000), Grace::Declared).await;
    assert!(about(given, MAX_STOP_GRACE), "{given:?}");
}

/// A hurried stop (asked twice, the shutdown out of time) gives its own short grace, whatever the plan declares.
#[tokio::test(flavor = "current_thread")]
async fn a_hurried_stop_does_not_wait_out_a_declared_grace() {
    let (given, _) = killed_after("hurried", Some(30_000), Duration::from_secs(2).into()).await;
    assert!(about(given, Duration::from_secs(2)), "{given:?}");
}
