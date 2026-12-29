//! Following the engine without a gap ("one fact, one owner"): the lists are read once and the
//! events follow from the read's number, so a change made between the two is seen; a new connection resumes from
//! the event the model expects next and reads nothing again; and when the engine no longer holds that far back,
//! the engine is read whole again. Held twice: on `Client::follow` itself (the one the terminal UI's edge calls)
//! and on the app's hub, against the scripted engine on a real socket.
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use doze_containers_client::Client;
use doze_containers_client::control::{ContainerPhase, ContainerView, Event, EventKind};
use doze_containers_client::fake::FakeEngine;
use doze_desk::containers::Reach;
use doze_desk::containers::fixtures::{NOW, evening};
use doze_desk::{EngineSource, Hub, Options};
use serde_json::{Value, json};

fn run_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dzr-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A container of the evening's, renamed, in `phase`.
fn container(name: &str, phase: ContainerPhase) -> ContainerView {
    let mut c = evening().containers[0].view.clone();
    c.id = format!("{name:0<64}");
    c.name = name.to_owned();
    c.phase = phase;
    c
}

/// The event numbered `seq`: `c` as it now is.
fn told(seq: u64, c: &ContainerView) -> Value {
    let e = Event {
        seq,
        at_ms: NOW,
        kind: EventKind::Container(Box::new(c.clone())),
    };
    json!({"event": e})
}

/// The engine's answers: its view numbered `seq` (each `seqs` once, in order, then the last again), the evening's
/// containers, nothing else kept, and `events` as `streams` say (`since` → its frames; `"open"` leaves it open).
fn script(seqs: &[u64], streams: &[(u64, Vec<Value>, bool)]) -> String {
    let e = evening();
    let containers: Vec<_> = e.containers.iter().map(|c| &c.view).collect();
    let mut lines = vec![json!({"hello": {"proto": 1, "version": "0.1.7"}}).to_string()];
    for (n, seq) in seqs.iter().enumerate() {
        let mut v = serde_json::to_value(e.known.engine.as_ref().unwrap()).unwrap();
        v["seq"] = json!(seq);
        let repeat = n + 1 == seqs.len();
        lines.push(
            json!({"on": "engine.status", "frames": [{"ok": {"engine": v}}], "repeat": repeat})
                .to_string(),
        );
    }
    for (on, frames) in [
        (
            "container.list",
            json!([{"ok": {"containers": containers}}]),
        ),
        ("image.list", json!([{"ok": {"images": []}}])),
        ("volume.list", json!([{"ok": {"volumes": []}}])),
        ("stats", json!([{"ok": {"done": {}}}])),
    ] {
        lines.push(json!({"on": on, "frames": frames, "repeat": true}).to_string());
    }
    for (since, events, end) in streams {
        let mut frames = vec![json!({"ok": {"done": {}}})];
        frames.extend(events.iter().cloned());
        if *end {
            frames.push(json!({"end": {}}));
        }
        lines.push(json!({"on": "events", "when": {"since": since}, "frames": frames}).to_string());
    }
    lines.join("\n")
}

fn count(engine: &FakeEngine, op: &str) -> usize {
    engine.ops().iter().filter(|o| *o == op).count()
}

/// The `since` of each `events` asked for, in order.
fn asked_since(engine: &FakeEngine) -> Vec<u64> {
    engine
        .seen()
        .iter()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["op"] == "events")
        .map(|v| v["since"].as_u64().unwrap())
        .collect()
}

/// `Client::follow` once: what it read whole (the `since` each read said), and the events it handed on.
fn follow(engine: &FakeEngine, next: Option<u64>, want: usize) -> (Vec<Option<u64>>, Vec<u64>) {
    let mut c = Client::connect_as(engine.socket(), "test", "0").unwrap();
    let (mut reads, mut seqs) = (Vec::new(), Vec::new());
    c.follow(
        next,
        |c| {
            let s = doze_containers_view::fold::Snapshot::read(|op| c.call(op))?;
            reads.push(s.engine.seq);
            Ok(s.engine.seq)
        },
        |e| {
            seqs.push(e.seq);
            seqs.len() < want
        },
    )
    .unwrap();
    (reads, seqs)
}

/// The three ways a follow begins: from a read (the events from its number, the one made in between among them),
/// resumed (the last one seen is skipped, nothing is read), and resumed too late (read whole, then from there).
#[test]
fn follow_reads_once_resumes_and_reads_again_only_when_too_old() {
    let run = run_dir("follow");
    let x = container("x", ContainerPhase::Running);
    let streams = vec![
        // From the read at 7: the event made between the read and the subscription comes first.
        (7, vec![told(7, &x), told(8, &x)], false),
        // Resumed for 9: the engine replays 8 (seen) then 9.
        (8, vec![told(8, &x), told(9, &x)], false),
        // Resumed for 40: the engine holds nothing before 60.
        (39, vec![told(60, &x)], false),
        // The read again, at 61.
        (61, vec![told(61, &x)], false),
    ];
    let engine = FakeEngine::start(&run, &script(&[7, 61], &streams)).unwrap();
    assert_eq!(follow(&engine, None, 2), (vec![Some(7)], vec![7, 8]));
    assert_eq!(
        follow(&engine, Some(9), 1),
        (vec![], vec![9]),
        "resumed: read nothing, 8 skipped"
    );
    assert_eq!(count(&engine, "container.list"), 1);
    assert_eq!(
        follow(&engine, Some(40), 1),
        (vec![Some(61)], vec![61]),
        "too old: read whole again"
    );
    assert_eq!(asked_since(&engine), [7, 8, 39, 61]);
    drop(engine);
    let _ = std::fs::remove_dir_all(&run);
}

fn hub(engine: &FakeEngine, run: &std::path::Path) -> Hub {
    let mut o = Options::new(run.join("home"));
    o.engine = EngineSource::Socket(engine.socket().to_owned());
    Hub::start(o)
}

fn phase(h: &Hub, name: &str) -> Option<ContainerPhase> {
    h.engine()
        .containers
        .iter()
        .find(|c| c.name == name)
        .map(|c| c.phase)
}

/// Row 9: a container started after the engine's view was read and before the hub subscribed is on the page: the
/// lists say nothing of it, the events from the view's number do.
#[test]
fn a_change_between_the_read_and_the_subscription_is_seen() {
    let run = run_dir("between");
    let x = container("between", ContainerPhase::Running);
    let engine = FakeEngine::start(&run, &script(&[7], &[(7, vec![told(7, &x)], false)])).unwrap();
    let h = hub(&engine, &run);
    until("the container started in between", || {
        phase(&h, "between") == Some(ContainerPhase::Running)
    });
    assert_eq!(asked_since(&engine), [7]);
    assert_eq!(h.engine().next, Some(8));
    drop(h);
    let _ = std::fs::remove_dir_all(&run);
}

/// A connection that ends is followed again from where the hub left: the replay's first event is the last one seen
/// (skipped), the lists are not read again, and what happened while it was away is folded. When the engine has
/// let go of that far back, the hub reads it whole again and follows from there.
#[test]
fn the_hub_resumes_a_connection_and_reads_again_only_when_too_old() {
    let run = run_dir("resume");
    let (a, b, c) = (
        container("aa", ContainerPhase::Running),
        container("bb", ContainerPhase::Running),
        container("cc", ContainerPhase::Running),
    );
    let streams = vec![
        // The first connection: event 7, then the engine goes.
        (7, vec![told(7, &a)], true),
        // Resumed from 7 (the last seen): 8 happened while away; then the engine goes again.
        (7, vec![told(7, &a), told(8, &b)], true),
        // Resumed from 8: the engine holds nothing before 50; the hub reads it whole (at 51).
        (8, vec![told(50, &c)], false),
        (51, vec![told(51, &c)], false),
    ];
    let engine = FakeEngine::start(&run, &script(&[7, 51], &streams)).unwrap();
    let h = hub(&engine, &run);
    until("resumed, with what happened away", || {
        phase(&h, "bb") == Some(ContainerPhase::Running)
    });
    assert_eq!(
        count(&engine, "container.list"),
        1,
        "a resume reads no list"
    );
    until("read again when too old", || phase(&h, "cc").is_some());
    until("following from the new read", || {
        asked_since(&engine).len() == 4
    });
    assert_eq!(asked_since(&engine), [7, 7, 8, 51]);
    assert_eq!(count(&engine, "container.list"), 2);
    until("connected", || h.engine().reach == Reach::Connected);
    assert_eq!(h.engine().next, Some(52));
    drop(h);
    let _ = std::fs::remove_dir_all(&run);
}
