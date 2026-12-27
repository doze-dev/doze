//! The shutdown stops things in order until its deadline. A dependant that will not stop holds up what it needs only until
//! then: what still waits is then stopped too, all at once, and each has the time to stop that it declares. The database at
//! the bottom of a chain does not pay for the app at its top. Nothing is left running.
#![allow(clippy::unwrap_used)] // test code

mod common;

use common::*;
use doze_engine::{Cause, Engine, ProcessSpec};
use std::time::{Duration, Instant};

fn slept(d: &Dir, name: &str, how: &str) -> bool {
    doze_journal::read(&d.path().join("run/journal.jsonl")).is_ok_and(|j| {
        j.iter()
            .any(|ev| ev.kind == "sleep" && ev.instance == name && ev.detail.contains(how))
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stuck_stop_at_the_top_of_a_chain_does_not_hold_the_shutdown_for_ever() {
    let d = Dir::new("deadline");
    // web ignores SIGTERM; it needs api, which needs db.
    let mut stuck = ProcessSpec::new(run(&["ignore"]), d.path());
    stuck.stop_timeout = Duration::from_secs(5);
    let e = Engine::builder("t", d.path())
        .service(svc("db", listener(&d, 0)))
        .service(svc("api", listener(&d, 0)).needs("db"))
        .service(svc("web", stuck).needs("api"))
        .build()
        .unwrap();
    e.wake("web", Cause::Command).await.unwrap();
    let pids = [pid_of(&e, "web"), pid_of(&e, "api"), pid_of(&e, "db")];
    assert!(pids.iter().all(|p| *p > 0), "{pids:?}");
    let began = Instant::now();
    e.shutdown_within(Duration::from_secs(1)).await;
    let took = began.elapsed();
    assert!(all_gone(&pids).await, "left running: {pids:?}");
    // The bound is loose for a loaded machine.
    assert!(took < Duration::from_secs(30), "{took:?}");
    // The journal line is written as the stop task ends, which may be a moment after the pids are gone.
    let killed = || slept(&d, "web", "\"web\" did not exit within");
    assert!(eventually(Duration::from_secs(10), killed).await);
    for name in ["api", "db"] {
        let slept = || slept(&d, name, "");
        assert!(eventually(Duration::from_secs(10), slept).await, "{name}");
    }
}

/// It had 2 s when the deadline came while it waited its turn, whatever it declared.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_waited_its_turn_has_its_own_time_after_the_deadline() {
    let d = Dir::new("deadline-own");
    let saves = |name: &str, secs: u32| {
        let line = format!(
            "trap 'sleep {secs}; echo saved > {0}/{name}; exit 0' TERM; while :; do sleep 0.05; done",
            d.path().display()
        );
        let mut spec = ProcessSpec::new(vec!["/bin/sh".into(), "-c".into(), line], d.path());
        spec.stop_timeout = Duration::from_secs(20);
        spec
    };
    let e = Engine::builder("t", d.path())
        .service(svc("db", saves("db", 4)))
        .service(svc("web", saves("web", 4)).needs("db"))
        .build()
        .unwrap();
    e.wake("web", Cause::Command).await.unwrap();
    // Their traps are set.
    tokio::time::sleep(Duration::from_millis(500)).await;
    e.shutdown_within(Duration::from_secs(1)).await;
    assert!(d.file("db").exists(), "what waited was killed early");
    assert!(d.file("web").exists(), "what was stopping was killed early");
}
