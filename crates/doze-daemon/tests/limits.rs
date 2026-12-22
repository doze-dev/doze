//! The control channel's caps: a connection runs at most so many requests and streams (a failed or refused one gives
//! its place back), the daemon takes at most so many connections, and sockets that never say hello lose theirs;
//! stopping ends the accept at once, and only stopping does. (A client that stops reading: slow_client.rs.)
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)] // test code

#[path = "support/control.rs"]
mod control;

use control::{Raw, connect, daemon};
use doze_daemon::Limits;
use doze_os::local::LocalStream;
use std::time::{Duration, Instant};

/// A connection runs at most `in_flight` requests and streams; past it a request is refused at once, and once one ends
/// there is room again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_runs_at_most_its_cap() {
    let limits = Limits {
        in_flight: 3,
        ..Limits::default()
    };
    let Some((_d, s, sock)) = daemon("inflight", limits) else {
        return;
    };
    let mut c = Raw::greeted(&sock);
    for id in 1..=3 {
        c.say(&format!(
            r#"{{"id":{id},"op":"subscribe","topics":["instances"]}}"#
        ));
        assert_eq!(c.answer(id)["ok"], true);
    }
    c.say(r#"{"id":4,"op":"status"}"#);
    let refused = c.answer(4);
    assert_ne!(refused["ok"], true);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("3 requests and streams running"),
        "{refused}"
    );
    // Another connection has its own room.
    let mut other = Raw::greeted(&sock);
    other.say(r#"{"id":1,"op":"status"}"#);
    assert_eq!(other.answer(1)["ok"], true);
    // Cancelling a stream makes room.
    c.say(r#"{"id":2,"op":"cancel"}"#);
    loop {
        let f = c.hear();
        if f["id"] == 2 && f["end"] == true {
            break;
        }
    }
    let mut room = false;
    // Retried, not timed: the place goes when the cancelled stream's task ends.
    for id in 10..260 {
        c.say(&format!(r#"{{"id":{id},"op":"status"}}"#));
        if c.answer(id)["ok"] == true {
            room = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(room, "a cancelled stream still counts against the cap");
    s.stop();
}

/// Past `connections` a client is told why in place of the hello's answer and closed; a slot freed is taken again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_daemon_takes_at_most_its_connections() {
    let limits = Limits {
        connections: 2,
        ..Limits::default()
    };
    let Some((_d, s, sock)) = daemon("conns", limits) else {
        return;
    };
    let a = Raw::greeted(&sock);
    let _b = Raw::greeted(&sock);
    let mut c = Raw::open(&sock);
    c.hello();
    let refused = c.hear();
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("serving 2 control connections"),
        "{refused}"
    );
    // Closed after at most a moment (the refusal is written with a 200 ms bound); the rest is room for a loaded runner.
    assert!(c.closed_within(Duration::from_secs(10)));
    drop(a);
    let mut took = false;
    // Retried, not timed: the slot goes when the daemon reads the end of the closed connection.
    for _ in 0..250 {
        let mut d = Raw::open(&sock);
        d.hello();
        if d.try_hear().is_some_and(|f| f.get("hello").is_some()) {
            took = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(took, "a closed connection still counts against the cap");
    s.stop();
}

/// Stopping ends the accept at once and takes the socket away; a connection already open is not cut.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopping_ends_the_accept() {
    let Some((_d, s, sock)) = daemon("stop", Limits::default()) else {
        return;
    };
    let mut open = Raw::greeted(&sock);
    let at = Instant::now();
    s.stop();
    // It waits for nothing (no thread to join): even a loaded runner returns from it in well under this.
    assert!(at.elapsed() < Duration::from_secs(1));
    assert!(!sock.exists(), "the socket goes with the server");
    assert!(LocalStream::connect(&sock).is_err());
    open.say(r#"{"id":1,"op":"status"}"#);
    assert_eq!(open.answer(1)["ok"], true);
}

/// Sockets that never say hello hold no slot past the hello deadline: with the cap (128, the default) full of them a
/// real client is turned away, and once the deadline passes it gets in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn silent_sockets_do_not_lock_out_clients() {
    let limits = Limits {
        // WHY 3 s: long enough that the daemon accepts and counts all 128 before the first is closed even on a loaded
        // runner (the accepts take milliseconds here), short enough to wait out.
        hello: Duration::from_secs(3),
        ..Limits::default()
    };
    let cap = limits.connections;
    let Some((_d, s, sock)) = daemon("silent", limits) else {
        return;
    };
    // The test's clients and the daemon share one process: 128 sockets are 256 descriptors, macOS's default limit.
    #[cfg(unix)]
    rlimit::increase_nofile_limit(4096).unwrap();
    let silent: Vec<LocalStream> = (0..cap).map(|_| connect(&sock)).collect();
    // Accepted in order: this one is counted after every silent one.
    let mut early = Raw::open(&sock);
    early.hello();
    let refused = early.hear();
    assert!(
        refused["error"]
            .as_str()
            .unwrap_or_default()
            .contains(&format!("serving {cap} control connections")),
        "{refused}"
    );
    // Retried, not timed: the deadline is 3 s; up to 30 s is room for a loaded runner.
    let mut took = false;
    let from = Instant::now();
    while from.elapsed() < Duration::from_secs(30) {
        let mut c = Raw::open(&sock);
        c.hello();
        if c.try_hear().is_some_and(|f| f.get("hello").is_some()) {
            c.say(r#"{"id":1,"op":"status"}"#);
            assert_eq!(c.answer(1)["ok"], true);
            took = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        took,
        "silent sockets still hold every slot past the hello deadline"
    );
    drop(silent);
    s.stop();
}

/// A request that fails lets its place go: with room for one, a failed wake leaves room for the next request.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_request_lets_its_place_go() {
    let limits = Limits {
        in_flight: 1,
        ..Limits::default()
    };
    let Some((_d, s, sock)) = daemon("failed", limits) else {
        return;
    };
    let mut c = Raw::greeted(&sock);
    c.say(r#"{"id":1,"op":"wake","db":"nosuch"}"#);
    assert_ne!(c.answer(1)["ok"], true);
    // The place goes just after the answer is queued: a moment of retrying, not a fixed wait.
    let mut ok = false;
    for id in 2..200 {
        c.say(&format!(r#"{{"id":{id},"op":"status"}}"#));
        if c.answer(id)["ok"] == true {
            ok = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(ok, "a failed request kept its place");
    s.stop();
}

/// A stream id that is open already is refused; once that stream has ended (its `end` read) the id can be used again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_stream_id_is_not_used_twice() {
    let Some((_d, s, sock)) = daemon("dup", Limits::default()) else {
        return;
    };
    let mut c = Raw::greeted(&sock);
    c.say(r#"{"id":5,"op":"subscribe","topics":["instances"]}"#);
    assert_eq!(c.answer(5)["ok"], true);
    c.say(r#"{"id":5,"op":"subscribe","topics":["instances"]}"#);
    let again = c.answer(5);
    assert!(
        again["error"]
            .as_str()
            .unwrap_or_default()
            .contains("already an open stream"),
        "{again}"
    );
    c.say(r#"{"id":5,"op":"cancel"}"#);
    loop {
        let f = c.hear();
        if f["id"] == 5 && f["end"] == true {
            break;
        }
    }
    // The daemon queues the `end` just before it lets the id go, so a client that reuses the id the instant it reads
    // the `end` can be told once more that it is open, and asks again.
    let mut free = false;
    for _ in 0..200 {
        c.say(r#"{"id":5,"op":"subscribe","topics":["instances"]}"#);
        let answer = c.answer(5);
        if answer["ok"] == true {
            free = true;
            break;
        }
        let said = answer["error"].as_str().unwrap_or_default();
        assert!(said.contains("already an open stream"), "{answer}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(free, "the id is free once its stream has ended");
    s.stop();
}

/// Only `stop` ends the accept: a `Serving` dropped without it (a caller that keeps only the daemon) serves on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_serving_does_not_stop_it() {
    let Some((_d, s, sock)) = daemon("dropped", Limits::default()) else {
        return;
    };
    drop(s);
    // Give a wrongly woken accept loop the time to return.
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut c = Raw::greeted(&sock);
    c.say(r#"{"id":1,"op":"status"}"#);
    assert_eq!(c.answer(1)["ok"], true);
}
