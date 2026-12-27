//! `follow.rs` against the scripted engine: what is asked of it, and what is passed on.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::follow::Follower;
use super::output::Cursor;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const HELLO: &str = r#"{"hello": {"proto": 1, "version": "0.1.10"}}"#;
const OLD: &str = "2025-12-24T18:00:00.000000001Z ready\n";
/// 2025-12-24T18:13:20.123Z
const START: u64 = 1_766_600_000_123;
const READY: &str = "2025-12-24T18:13:20.123000001Z ready\n";
const NEXT: &str = "2025-12-24T18:13:20.200000000Z next\n";

struct Scene {
    dir: PathBuf,
    engine: FakeEngine,
    said: Arc<Mutex<String>>,
    follower: Follower,
}

impl Scene {
    fn new(tag: &str, lines: &[Value]) -> Scene {
        let dir = std::env::temp_dir().join(format!("dzfo-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let script: Vec<String> = std::iter::once(HELLO.to_owned())
            .chain(lines.iter().map(Value::to_string))
            .collect();
        let engine = FakeEngine::start(&dir.join("run"), &script.join("\n")).unwrap();
        let said = Arc::new(Mutex::new(String::new()));
        let to = Arc::clone(&said);
        let follower = Follower::new(
            &dir.join("run/engine.sock"),
            "c",
            Cursor::at_start(START, false),
            move |stream, text| {
                let text = std::str::from_utf8(text).unwrap();
                to.lock().unwrap().push_str(&format!("{stream}:{text}"));
            },
        );
        Scene {
            dir,
            engine,
            said,
            follower,
        }
    }

    fn said(&self) -> String {
        self.said.lock().unwrap().clone()
    }

    /// The `tail` of each asking for the log.
    fn tails(&self) -> Vec<Value> {
        let asked = self.engine.seen();
        let asked = asked
            .iter()
            .map(|l| serde_json::from_str::<Value>(l).unwrap());
        asked
            .filter(|r| r["op"] == "container.logs")
            .map(|r| r["tail"].clone())
            .collect()
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The container, looked at once.
fn is(phase: &str, tty: bool) -> Value {
    let mut c = json!({"id": "5ea7", "name": "c", "image": "i", "image_digest":
        "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": phase,
        "created_ms": 1, "started_ms": START, "request": {"tty": tty}, "sleep": {"rule": "never"}});
    if phase == "exited" {
        c["exit_code"] = json!(3);
    }
    json!({"on": "container.inspect", "frames": [{"ok": {"container": c}}]})
}

/// An asking for the log, answered with ticket `t`.
fn asked(t: &str) -> Value {
    json!({"on": "container.logs", "frames": [{"ok": {"stream": t}}]})
}

/// What ticket `t` gives, in frames, before its stream ends.
fn gives(t: &str, frames: &[(u8, &str)]) -> Value {
    json!({"on": "stream", "when": {"stream": t}, "frames": frames})
}

#[test]
fn a_ready_line_printed_before_it_is_followed_is_passed_on_and_an_old_one_is_not() {
    let s = Scene::new(
        "ready",
        &[
            is("running", false),
            asked("A"),
            gives("A", &[(1, OLD), (1, READY)]),
            is("exited", false),
            asked("B"),
            gives("B", &[(1, OLD), (1, READY)]),
        ],
    );
    assert_eq!(s.follower.follow(), Ok(Some(3)));
    assert_eq!(s.said(), "1:ready\n");
    assert_eq!(s.tails(), [256, 256]);
}

/// Its container was stopped by someone: its process waits for as long as there is an engine, also a next one, and no longer.
#[test]
fn it_waits_for_an_engine_and_not_for_ever() {
    let events = json!({"on": "events", "frames": [{"ok": {"done": {}}}]});
    let Scene {
        dir,
        engine,
        follower,
        ..
    } = &mut Scene::new("noengine", std::slice::from_ref(&events));
    let follower = std::mem::replace(
        follower,
        Follower::new(
            &dir.join("run/engine.sock"),
            "c",
            Cursor::at_start(START, false),
            |_, _| {},
        ),
    );
    let follower = follower.with_patience(std::time::Duration::from_secs(3));
    let waits = std::thread::spawn(move || follower.until_no_engine());
    let follows = |engine: &FakeEngine| {
        for _ in 0..400 {
            if engine.open("events") == 1 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("it does not follow it");
    };
    follows(engine);
    engine.hang_up();
    engine.answer(&events.to_string()).unwrap();
    follows(engine);
    assert!(!waits.is_finished());
    let run = dir.join("run");
    let none = FakeEngine::start(&dir.join("none"), HELLO).unwrap();
    drop(std::mem::replace(engine, none));
    assert!(!run.join("engine.sock").exists());
    let why = waits.join().unwrap().unwrap();
    assert!(!why.is_empty());
}

/// It ends before its output is followed, or while the first asking finds nothing yet: its error is read all the same.
#[test]
fn an_error_of_a_container_that_ends_at_once_is_passed_on() {
    let error = (2, "2025-12-24T18:13:20.124000000Z no such table\n");
    let over = [
        is("exited", false),
        asked("B"),
        gives("B", &[(1, OLD), error]),
    ];
    let s = Scene::new("over", &over);
    assert_eq!(s.follower.follow(), Ok(Some(3)));
    assert_eq!(s.said(), "2:no such table\n");

    let mut early = vec![is("running", false), asked("A"), gives("A", &[])];
    early.extend(over);
    let s = Scene::new("early", &early);
    assert_eq!(s.follower.follow(), Ok(Some(3)));
    assert_eq!(s.said(), "2:no such table\n");
}

/// The stream breaks within a line, and the engine is gone for a moment: nothing is lost, nothing said twice.
#[test]
fn a_stream_that_breaks_goes_on_where_it_was() {
    for tty in [false, true] {
        let stream = |t: &str, text: &str, cut: usize| {
            if tty {
                json!({"on": "stream", "when": {"stream": t}, "raw": text[..text.len() - cut]})
            } else {
                gives(t, &[(1, OLD), (1, READY), (1, NEXT)][..3 - cut.min(1)])
            }
        };
        let all = [OLD, READY, NEXT].concat();
        let lines = [
            is("running", tty),
            asked("A"),
            stream("A", &all, 3),
            is("running", tty),
            json!({"on": "container.logs", "frames": []}),
            is("exited", tty),
            asked("B"),
            stream("B", &all, 0),
        ];
        let s = Scene::new(if tty { "broke-tty" } else { "broke" }, &lines);
        // An asking that is never answered: the engine goes and comes back, as its connections do.
        let ended = std::thread::scope(|on| {
            let follows = on.spawn(|| s.follower.follow());
            while s.tails().len() < 2 && !follows.is_finished() {
                std::thread::yield_now();
            }
            s.engine.hang_up();
            follows.join().unwrap()
        });
        assert_eq!(ended, Ok(Some(3)), "tty {tty}");
        assert_eq!(s.said(), "1:ready\n1:next\n", "tty {tty}");
    }
}

/// The stream of one that has ended breaks within a line: its exit is not said before the line is read.
#[test]
fn an_exit_waits_for_the_last_line() {
    let begun = json!({"on": "stream", "when": {"stream": "A"}, "raw": "\u{2}\0\0\0\0\0\0\u{30}2025-12-24T18:"});
    let error = (2, "2025-12-24T18:13:20.124000000Z no such table\n");
    let lines = [
        is("exited", false),
        asked("A"),
        begun,
        is("exited", false),
        asked("B"),
        gives("B", &[(1, OLD), error]),
    ];
    let s = Scene::new("within", &lines);
    assert_eq!(s.follower.follow(), Ok(Some(3)));
    assert_eq!(s.said(), "2:no such table\n");
}

/// Stopped by someone it did not end by itself, and says no exit; and nothing is passed on once the process ends.
#[test]
fn one_stopped_by_someone_says_no_exit() {
    let mut stopped = is("exited", false);
    stopped["frames"][0]["ok"]["container"]["stopped_by"] = json!("docker");
    let lines = [
        stopped,
        asked("A"),
        gives("A", &[(1, READY)]),
        asked("B"),
        gives("B", &[(1, READY)]),
    ];
    let s = Scene::new("stopped", &lines);
    assert_eq!(s.follower.follow(), Ok(None));
    assert_eq!(s.said(), "1:ready\n");

    let s = Scene::new(
        "ends",
        &[
            is("exited", false),
            asked("A"),
            gives("A", &[(1, OLD), (1, READY)]),
        ],
    );
    s.follower.finish();
    s.engine.answer(&is("exited", false).to_string()).unwrap();
    s.engine.answer(&asked("B").to_string()).unwrap();
    s.engine
        .answer(&gives("B", &[(1, READY), (1, NEXT)]).to_string())
        .unwrap();
    s.follower.follow().unwrap();
    assert_eq!(s.said(), "1:ready\n");
}

/// Put to sleep, it prints its last line while the process is on its way out: the end of the process reads it, once.
#[test]
fn the_last_lines_before_a_sleep_are_passed_on() {
    let s = Scene::new(
        "sleep",
        &[
            is("asleep", false),
            asked("A"),
            gives("A", &[(1, OLD), (1, READY), (1, NEXT)]),
        ],
    );
    s.follower.finish();
    assert_eq!(s.said(), "1:ready\nnext\n");
    let last: Value = serde_json::from_str(s.engine.seen().last().unwrap()).unwrap();
    assert_eq!(
        (&last["tail"], &last["follow"]),
        (&json!(256), &json!(false))
    );
}
