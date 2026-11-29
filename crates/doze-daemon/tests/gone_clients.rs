//! Clients that start long requests and leave cannot pile work up in the daemon: a unary request runs to its end after
//! its client goes (Go ran them on the daemon's context), but until it ends it keeps its connection's slot and its
//! places, so the connection cap and the daemon-wide cap bound what gone clients leave running.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)] // test code

#[path = "support/control.rs"]
mod control;

use control::{Raw, temp};
use doze_daemon::{Daemon, Limits, StackInfo};
use doze_engine::{Engine, Probe, ProcessSpec, Service};
use std::collections::BTreeMap;
use std::time::Duration;

/// How long a `wake` of the slow service runs: its readiness never comes, so the wake fails when this runs out.
const SLOW: Duration = Duration::from_secs(3);

/// A daemon with one service, `slow`, whose wake runs [`SLOW`] and fails, and the caps the test needs.
fn slow_daemon() -> (Engine, doze_daemon::Serving, std::path::PathBuf) {
    let dir = temp("gone");
    let mut spec = ProcessSpec::new(["/bin/sh", "-c", "exec sleep 600"], &dir);
    spec.ready = Some(Probe::Log("a line it never prints".into()));
    spec.ready_timeout = SLOW;
    let e = Engine::builder("t", &dir)
        .service(Service::process("slow", spec))
        .build()
        .unwrap();
    let sock = dir.join("run/doze.admin.sock");
    let limits = Limits {
        connections: 2,
        in_flight: 4,
        all_in_flight: 6,
        ..Limits::default()
    };
    let d = Daemon::at(
        e.clone(),
        BTreeMap::new(),
        StackInfo::default(),
        sock.clone(),
    )
    .with_limits(limits);
    (e, d.serve().unwrap(), sock)
}

/// Connection A starts 4 slow wakes (its connection's cap) and leaves; while they run:
/// - its slot is still taken, so with a cap of 2 connections B gets in and C is turned away;
/// - the daemon-wide cap (6) leaves B room for 2 more, and the third is refused at once.
///
/// Once A's wakes have ended its slot is free again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn requests_of_gone_clients_keep_their_slots_and_places_until_they_end() {
    let (e, s, sock) = slow_daemon();

    let mut a = Raw::greeted(&sock);
    for id in 1..=4 {
        a.say(&format!(r#"{{"id":{id},"op":"wake","db":"slow"}}"#));
    }
    // A request that came after the four would be refused: they are all running.
    a.say(r#"{"id":5,"op":"status"}"#);
    assert!(
        a.answer(5)["error"]
            .as_str()
            .unwrap()
            .contains("4 requests and streams running")
    );
    drop(a);

    // B gets the second slot; A's is still taken by its running wakes.
    let mut b = Raw::greeted(&sock);
    let mut c = Raw::open(&sock);
    c.hello();
    let refused = c.hear();
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("serving 2 control connections"),
        "a gone client's running requests gave its slot back: {refused}"
    );
    // The daemon runs 6 at most: A's 4 and 2 of B's.
    for id in 1..=3 {
        b.say(&format!(r#"{{"id":{id},"op":"wake","db":"slow"}}"#));
    }
    let third = b.answer(3);
    assert!(
        third["error"]
            .as_str()
            .unwrap()
            .contains("the daemon is running 6 requests"),
        "{third}"
    );
    drop(b);

    // Once the wakes have ended (SLOW after each began), the slots are free again. Retried, not timed: a loaded runner
    // takes longer.
    let mut took = false;
    for _ in 0..300 {
        let mut d = Raw::open(&sock);
        d.hello();
        if d.try_hear().is_some_and(|f| f.get("hello").is_some()) {
            took = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(took, "the slots stayed taken after the requests ended");
    s.stop();
    e.shutdown().await;
}
