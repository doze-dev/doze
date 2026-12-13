//! A module declares how long each process gets to stop (`Process::stop_grace_ms`, module protocol 2.3): a data store
//! that writes its data on the way out is given that long, not the 8 s an app gets, and one that never exits is still
//! killed at the end of it, and that is said. The 2026-11-28 market valkey was killed at 8 s and lost its snapshot.
//!
//! Unix only. WHY: these tests run the stop on a paused clock, and on Windows (CI, 2026-11-30) the paused clock did
//! not move while the process tree waited for its leader to exit: the 20 s and 120 s graces took about an hour each and
//! the binary hit the 2 h job limit. Their stop commands are `/bin/sh` scripts too, which Windows does not have, and
//! the helper there is stopped by CTRL_BREAK, not SIGTERM. What each grace is (declared, default, capped, hurried) is
//! checked on every system by `exec_stop`'s unit tests; how a stop command and the signal share it is the Unix
//! machinery tested here.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)] // test code

mod common;

use common::*;
use doze_engine::exec::{self, Grace, MAX_STOP_GRACE, STOP_GRACE, Why};
use doze_engine::logs::RunLog;
use doze_engine::supervise::Handle;
use doze_module_proto::msg::run::{Plan, Process, Ready, StopHow};
use std::time::Duration;

/// The helper ignoring SIGTERM, ready once its handlers are in; `grace_ms` as its plan declares.
fn stubborn(name: &str, grace_ms: Option<u32>, stop: Option<StopHow>) -> Process {
    Process {
        name: name.into(),
        program: HELPER.into(),
        args: vec!["ignore".into()],
        env: Default::default(),
        dir: None,
        after: vec![],
        ready: Some(Ready::LogLine("ignoring stop requests".into())),
        hooks: vec![],
        stop,
        stop_grace_ms: grace_ms,
        notify: false,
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

/// How a stubborn process's stop went: how long it was given before the kill, what the kill says, and its run's log.
struct Stopped {
    given: Duration,
    words: String,
    log: String,
}

/// Starts one stubborn process declaring `grace_ms` and stopped with `how` (a unit and a log of its own: each waits for
/// its own line), stops it with `grace` (on a paused clock when `paused`), and says how that went. It goes through the
/// supervisor's stop, as the engine's.
async fn stopped(
    name: &str,
    grace_ms: Option<u32>,
    how: Option<StopHow>,
    grace: Grace,
    paused: bool,
) -> Stopped {
    within_ceiling(name, stopped_on(name, grace_ms, how, grace, paused)).await
}

/// The most one stop here may take on the wall clock, whatever the test's own clock says: a paused clock that will not
/// move, or a process that will not die, fails the test at this ceiling instead of holding CI for hours.
const CEILING: Duration = Duration::from_secs(60);

/// `fut`, or a failure once [`CEILING`] has passed on the wall clock. A thread's sleep, not a timer: a paused clock
/// moves no timer.
async fn within_ceiling<T>(what: &str, fut: impl std::future::Future<Output = T>) -> T {
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        std::thread::sleep(CEILING);
        let _ = tx.send(());
    });
    tokio::select! {
        v = fut => v,
        _ = rx => panic!("stopping {what} took more than {CEILING:?} on the wall clock"),
    }
}

async fn stopped_on(
    name: &str,
    grace_ms: Option<u32>,
    how: Option<StopHow>,
    grace: Grace,
    paused: bool,
) -> Stopped {
    let d = Dir::new(name);
    let log = RunLog::open(&d.path().join("run"), name).unwrap();
    let plan = Plan {
        processes: vec![stubborn(name, grace_ms, how)],
    };
    let unit = exec::start(&plan, &log, Duration::from_secs(30), None)
        .await
        .unwrap();
    let pids = unit.pids();
    let handle = Handle::supervise(unit);
    if paused {
        tokio::time::pause();
    }
    let killed = handle.stop(Duration::ZERO, grace).await;
    if paused {
        tokio::time::resume();
    }
    assert!(all_gone(&pids).await, "left running: {pids:?}");
    let g = graces(&killed);
    assert_eq!(g.len(), 1, "{g:?}");
    Stopped {
        given: g[0].1,
        words: killed[0].words(),
        log: log.text(),
    }
}

/// [`stopped`] by its signal, on a paused clock: how long it was given, and what the kill says.
async fn killed_after(name: &str, grace_ms: Option<u32>, grace: Grace) -> (Duration, String) {
    let s = stopped(name, grace_ms, None, grace, true).await;
    (s.given, s.words)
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
    let (given, _) = killed_after(
        "hurried",
        Some(30_000),
        Grace::Exactly(Duration::from_secs(2)),
    )
    .await;
    assert!(about(given, Duration::from_secs(2)), "{given:?}");
}

fn sh(script: &str) -> Option<StopHow> {
    Some(StopHow::Command(vec![
        "/bin/sh".into(),
        "-c".into(),
        script.into(),
    ]))
}

/// A stop command that hangs does not double the grace: it gets the grace less the 2 s kept for the signal, and SIGTERM
/// those 2 s, not a fresh grace: 4 s declared ends at about 4 s, not 8. On the real clock: killing and reaping the
/// overrun command takes milliseconds, which a paused clock would stretch to their limits.
#[tokio::test(flavor = "current_thread")]
async fn a_hung_stop_command_does_not_double_the_grace() {
    let s = stopped(
        "hung",
        Some(4_000),
        sh("exec sleep 600"),
        Grace::Declared,
        false,
    )
    .await;
    // The upper bound is room for a loaded machine; a doubled grace is 8 s.
    assert!(
        s.given >= Duration::from_secs(4) && s.given < Duration::from_secs(6),
        "{:?}",
        s.given
    );
}

/// A stop command that fails says why in the instance's log (valkey's refusal to save), and SIGTERM asks in what is
/// left of the grace. On the real clock: the command must really run. 3 s declared.
#[tokio::test(flavor = "current_thread")]
async fn a_failing_stop_command_says_why_in_the_log() {
    let s = stopped(
        "refused",
        Some(3_000),
        sh("echo the store refused to save >&2; exit 1"),
        Grace::Declared,
        false,
    )
    .await;
    assert!(s.log.contains("the store refused to save"), "{}", s.log);
    // The grace in all, not twice it; the upper bound is room for a loaded machine.
    assert!(
        s.given >= Duration::from_secs(3) && s.given < Duration::from_secs(5),
        "{:?}",
        s.given
    );
}

/// A hurried stop (2 s) runs no stop command: there is no time for it, and its failure would only say so.
#[tokio::test(flavor = "current_thread")]
async fn a_hurried_stop_runs_no_stop_command() {
    let d = Dir::new("hurried-marker");
    let marker = d.path().join("asked");
    let s = stopped(
        "hurried-cmd",
        Some(30_000),
        sh(&format!("touch '{}'", marker.display())),
        Grace::Exactly(Duration::from_secs(2)),
        true,
    )
    .await;
    assert!(about(s.given, Duration::from_secs(2)), "{:?}", s.given);
    assert!(!marker.exists(), "the stop command ran");
}
