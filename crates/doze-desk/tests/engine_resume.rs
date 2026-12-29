//! Following the engine without a gap ("one fact, one owner"), against the scripted engine on a real socket: the lists
//! are read once and the events follow from the read's number, so a change made between the two is seen. The app's hub
//! reads the engine whole on every new connection, as another engine may answer there. `Client::follow` can also resume
//! from the event a client expects next, and then reads the engine whole only when it no longer holds that far back.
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

/// What the scripted engine answers from now on: its view numbered `seq`, these containers alone, and events that say
/// nothing, from whatever number they are asked.
fn holds(engine: &FakeEngine, seq: u64, containers: &[ContainerView]) {
    let mut v = serde_json::to_value(evening().known.engine.as_ref().unwrap()).unwrap();
    v["seq"] = json!(seq);
    for (on, ok) in [
        ("engine.status", json!({"engine": v})),
        ("container.list", json!({"containers": containers})),
        ("events", json!({"done": {}})),
    ] {
        let line = json!({"on": on, "frames": [{"ok": ok}], "repeat": true});
        engine.answer(&line.to_string()).unwrap();
    }
}

fn names(h: &Hub) -> Vec<String> {
    let mut all: Vec<String> = h
        .engine()
        .containers
        .iter()
        .map(|c| c.name.clone())
        .collect();
    all.sort();
    all
}

/// Another engine answers on the socket after a connection ended (an update, another home), and says nothing by itself:
/// whether its numbers are behind the first one's or have reached them, what the first one held goes, in one step. Until
/// it has been read, the last word stays and the hub does not say that it is connected.
#[test]
fn another_engine_on_the_socket_is_read_anew_before_it_is_said_to_answer() {
    for (at, seq) in [("behind", 2), ("reached", 7), ("past", 90)] {
        let run = run_dir(&format!("other-{at}"));
        let engine = FakeEngine::start(&run, &script(&[7], &[(7, vec![], false)])).unwrap();
        let h = hub(&engine, &run);
        until("connected", || h.engine().reach == Reach::Connected);
        until("following", || engine.open("events") == 1);
        let first = names(&h);
        assert!(!first.is_empty());

        holds(&engine, seq, &[container("bb", ContainerPhase::Running)]);
        engine.hold("engine.status");
        engine.hang_up();
        until("lost", || h.engine().reach == Reach::Lost);
        until("asked again", || count(&engine, "engine.status") == 2);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!((h.engine().reach, names(&h)), (Reach::Lost, first), "{at}");

        engine.let_go("engine.status");
        until("connected again", || h.engine().reach == Reach::Connected);
        assert_eq!(names(&h), ["bb"], "{at}: only what this engine holds");
        until("followed from its own number", || {
            asked_since(&engine) == [7, seq]
        });
        drop(h);
        let _ = std::fs::remove_dir_all(&run);
    }
}

/// The same engine again: what happened while the connection was away is there with the reading, and the charts of what
/// it still holds go on.
#[test]
fn what_happened_while_the_connection_was_away_is_read() {
    let run = run_dir("away");
    let aa = container("aa", ContainerPhase::Running);
    let engine = FakeEngine::start(&run, &script(&[7], &[(7, vec![told(7, &aa)], false)])).unwrap();
    let h = hub(&engine, &run);
    until("the first event", || phase(&h, "aa").is_some());
    let readings = h.engine().readings;
    holds(
        &engine,
        9,
        &[
            container("aa", ContainerPhase::Asleep),
            container("bb", ContainerPhase::Running),
        ],
    );
    engine.hang_up();
    until("read again", || {
        phase(&h, "aa") == Some(ContainerPhase::Asleep)
    });
    assert_eq!(phase(&h, "bb"), Some(ContainerPhase::Running));
    let e = h.engine();
    assert_eq!((e.reach, e.next), (Reach::Connected, Some(9)));
    assert_eq!(e.readings, readings + 1);
    drop(h);
    let _ = std::fs::remove_dir_all(&run);
}
