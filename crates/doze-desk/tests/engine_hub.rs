//! The engine hub against an engine on a real socket (the scripted one every client is tested against): what it
//! reads when it connects, that looking wakes nothing, the one hint, an event folded as it arrives, and an engine
//! that goes.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use doze_containers_client::control::VmPhase;
use doze_containers_client::fake::FakeEngine;
use doze_desk::containers::fixtures::{NOW, day, evening};
use doze_desk::containers::{EngineState, Reach};
use doze_desk::{EngineSource, Hub, Options};
use serde_json::{Value, json};

fn run_dir(name: &str) -> PathBuf {
    // Short: a Unix socket's path has little room.
    let dir = std::env::temp_dir().join(format!("dzh-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn line(on: &str, frames: Value) -> String {
    json!({"on": on, "frames": frames, "repeat": true}).to_string()
}

/// A script that answers everything the hub reads with what `state` holds, and leaves its streams open.
fn script(state: &EngineState) -> String {
    let done = json!([{"ok": {"done": {}}}]);
    [
        json!({"hello": {"proto": 1, "version": "0.1.2"}}).to_string(),
        line("engine.status", json!([{"ok": {"engine": state.engine}}])),
        line(
            "container.list",
            json!([{"ok": {"containers": state.containers}}]),
        ),
        line("image.list", json!([{"ok": {"images": state.images}}])),
        line("volume.list", json!([{"ok": {"volumes": state.volumes}}])),
        line(
            "disk.usage",
            json!([{"ok": {"disk": {"images_bytes": 1, "containers_bytes": 2, "volumes_bytes": 3,
                "build_cache_bytes": 0, "logs_bytes": 4, "reclaimable_bytes": 0}}}]),
        ),
        line(
            "disk.reclaim",
            json!([{"ok": {"reclaimed": {"dry_run": true, "images": [], "bytes": 0}}}]),
        ),
        line("events", done.clone()),
        line("stats", done),
        line("engine.wake", json!([{"ok": {"engine": day().engine}}])),
    ]
    .join("\n")
}

fn hub(engine: &FakeEngine, run: &std::path::Path) -> Hub {
    let mut o = Options::new(run.join("home"));
    o.engine = EngineSource::Socket(engine.socket().to_owned());
    Hub::start(o)
}

fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn count(engine: &FakeEngine, op: &str) -> usize {
    engine.ops().iter().filter(|o| *o == op).count()
}

#[test]
fn the_hub_reads_what_the_engine_keeps_and_looking_wakes_nothing() {
    let run = run_dir("reads");
    let engine = FakeEngine::start(&run, &script(&evening())).unwrap();
    let h = hub(&engine, &run);
    until("connected", || h.engine().reach == Reach::Connected);
    let seen = h.engine();
    assert_eq!(seen.engine.as_ref().unwrap().vm, VmPhase::Asleep);
    assert_eq!(seen.containers, evening().containers);
    assert!(seen.disk.is_some() && seen.dry_run.is_some());
    until("the events stream", || engine.open("events") == 1);
    // A window that shows samples the meters; neither that nor anything read wakes the engine.
    h.set_visible(true);
    until("the meters", || engine.open("stats") == 1);
    std::thread::sleep(Duration::from_millis(200));
    let ops = engine.ops();
    for never in [
        "engine.wake",
        "container.start",
        "container.exec",
        "engine.stop",
    ] {
        assert!(!ops.iter().any(|o| o == never), "{never} was sent: {ops:?}");
    }
    assert!(
        ops.iter().all(|o| [
            "engine.status",
            "container.list",
            "image.list",
            "volume.list",
            "disk.usage",
            "disk.reclaim",
            "events",
            "stats"
        ]
        .contains(&o.as_str())),
        "{ops:?}"
    );
    // The dry clean-up asks for nothing to be removed.
    assert!(
        engine
            .seen()
            .iter()
            .filter(|l| l.contains("disk.reclaim"))
            .all(|l| l.contains(r#""dry_run":true"#))
    );
    drop(h);
    drop(engine);
    let _ = std::fs::remove_dir_all(&run);
}

#[test]
fn opening_the_tab_sends_one_hint_and_only_to_an_engine_that_sleeps_with_containers() {
    let run = run_dir("hint");
    let engine = FakeEngine::start(&run, &script(&evening())).unwrap();
    let h = hub(&engine, &run);
    until("connected", || h.engine().reach == Reach::Connected);
    h.engine_hint();
    until("the hint", || count(&engine, "engine.wake") == 1);
    // The engine says it woke: the hub folds the event, and a second opening sends nothing.
    let mut awake = serde_json::to_value(day().engine.unwrap()).unwrap();
    awake["event"] = json!("engine");
    awake["seq"] = json!(1);
    awake["at_ms"] = json!(NOW);
    until("the events stream", || engine.open("events") == 1);
    assert_eq!(engine.push("events", &json!({"event": awake})), 1);
    until("awake", || {
        h.engine().engine.is_some_and(|v| v.vm == VmPhase::Awake)
    });
    h.engine_hint();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(count(&engine, "engine.wake"), 1);
    drop(h);
    drop(engine);
    let _ = std::fs::remove_dir_all(&run);
}

#[test]
fn an_engine_with_nothing_in_it_is_not_hinted_and_one_that_goes_is_not_started_again() {
    let run = run_dir("gone");
    let empty = EngineState {
        engine: evening().engine,
        ..EngineState::default()
    };
    let engine = FakeEngine::start(&run, &script(&empty)).unwrap();
    let socket = engine.socket().to_owned();
    let h = hub(&engine, &run);
    until("connected", || h.engine().reach == Reach::Connected);
    h.engine_hint();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(count(&engine, "engine.wake"), 0);
    drop(engine);
    until("lost", || h.engine().reach != Reach::Connected);
    // Something else now listens where the engine did (as launchd does, to start it on a connection) and no
    // daemon holds the lock: the hub's redial does not connect.
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    assert!(
        listener.accept().is_err(),
        "the hub connected to a socket no daemon serves"
    );
    drop(h);
    let _ = std::fs::remove_dir_all(&run);
}
