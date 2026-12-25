//! One fold, two surfaces (audit row 10, "one fact, one owner"): the app's engine state and the terminal UI's model
//! are given the same snapshot and the same events, every kind the engine sends, and hold the same engine model
//! after each one. What each keeps beside it (the app's charts, the UI's toasts and rows that say they stop) is its
//! own; what the engine said is the one fold's.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use doze_containers_client::control::Event;
use doze_containers_view::fold::{EngineModel, Snapshot};
use doze_desk::containers::EngineState;
use doze_desk::containers::fixtures::{NOW, day};
use serde_json::{Value, json};

/// The engine's events, in an order a day could bring them: a wake, a pull, a container made and woken, a notice
/// raised and taken back, the stock moved, a pull that fails, a sample, the engine asleep.
fn events(d: &EngineState) -> Vec<Value> {
    let web = &d.containers[0];
    let mut made = d.containers[1].clone();
    made.id = format!("{:0<64}", "made");
    made.name = "made".into();
    let image = &d.images[0];
    let mut used = image.clone();
    used.used_by = Some(vec![made.id.clone()]);
    let container = |c: &doze_containers_client::control::ContainerView| {
        let mut v = serde_json::to_value(c).unwrap();
        v["event"] = json!("container");
        v
    };
    let mut image_event = serde_json::to_value(&used).unwrap();
    image_event["event"] = json!("image");
    vec![
        json!({"event": "engine", "vm": "waking", "step": "boot", "running": 4, "version": "0.1.7"}),
        json!({"event": "engine", "vm": "waking", "step": "agent", "running": 4, "version": "0.1.7"}),
        json!({"event": "engine", "vm": "awake", "running": 4, "version": "0.1.7"}),
        json!({"event": "wake", "cause": "docker run", "took_ms": 431}),
        json!({"event": "pull", "step": "resolved", "layers": 2, "bytes": 9, "reference": "redis:8"}),
        json!({"event": "pull", "step": "layer", "digest": image.digest, "state": "done", "done_bytes": 9}),
        container(&made),
        json!({"event": "wake", "cause": "port", "took_ms": 702, "container": "made"}),
        json!({"event": "needs-you", "code": "host", "message": "m", "kind": "port-taken", "subject": "made",
               "since_ms": NOW}),
        image_event,
        json!({"event": "volume", "name": "fresh", "bytes": 1, "used_by": [], "anonymous": false}),
        json!({"event": "disk", "disk": d.disk, "reclaimable": {"dry_run": true, "images": [], "bytes": 0}}),
        json!({"event": "needs-you", "code": "host", "message": "m", "kind": "port-taken", "subject": "made",
               "cleared": true, "since_ms": NOW}),
        json!({"event": "needs-you", "code": "host", "message": "m", "kind": "pull-failed", "subject": "redis:8",
               "since_ms": NOW}),
        json!({"event": "stats", "footprint_bytes": 900u64 << 20,
               "containers": [{"id": web.id, "memory_bytes": 61u64 << 20, "cpu_usec": 1, "pids": 3}]}),
        json!({"event": "volume-removed", "name": "fresh"}),
        json!({"event": "image-removed", "digest": image.digest}),
        json!({"event": "container-removed", "id": made.id}),
        json!({"event": "exec-exited", "stream": "t", "exit_code": 0}),
        json!({"event": "something-newer"}),
        json!({"event": "engine", "vm": "asleep", "running": 0, "version": "0.1.7"}),
    ]
}

#[test]
fn the_app_and_the_terminal_ui_fold_the_same_events_to_the_same_model() {
    let d = day();
    let mut engine = d.known.engine.clone().unwrap();
    engine.seq = Some(7);
    let snapshot = Snapshot {
        engine,
        containers: d.containers.iter().map(|c| c.view.clone()).collect(),
        images: d.images.clone(),
        volumes: d.volumes.clone(),
        disk: d.disk,
        reclaimable: d.reclaimable.clone(),
    };
    let mut app = EngineState::default();
    app.load(snapshot.clone(), NOW);
    let mut tui = doze_containers_tui::Model::new(
        doze_containers_view::Invocation::DZC,
        doze_containers_view::Os::Mac,
        "0.1.0",
        false,
        NOW,
    );
    tui = doze_containers_tui::update(
        tui,
        doze_containers_tui::Msg::Snapshot(Box::new(snapshot)),
        NOW,
    )
    .0;
    assert_eq!(app.known, tui.known, "after the snapshot");
    let mut kinds = Vec::new();
    for (n, mut e) in events(&d).into_iter().enumerate() {
        let seq = 7 + n as u64;
        e["seq"] = json!(seq);
        e["at_ms"] = json!(NOW + n as u64 * 100);
        let event: Event = serde_json::from_value(e.clone()).unwrap();
        let before: EngineModel = app.known.clone();
        app.apply(&event);
        tui =
            doze_containers_tui::update(tui, doze_containers_tui::Msg::Event(event), NOW + 10_000)
                .0;
        let kind = e["event"].as_str().unwrap().to_owned();
        assert_eq!(app.known, tui.known, "after event {seq} ({kind})");
        if app.known != before {
            kinds.push(kind);
        }
    }
    assert_eq!(app.known.next, Some(28));
    // Every kind that carries something moved the model at least once: the sequence exercises them all.
    for kind in [
        "engine",
        "wake",
        "pull",
        "container",
        "needs-you",
        "image",
        "volume",
        "disk",
        "stats",
    ] {
        assert!(
            kinds.iter().any(|k| k == kind),
            "{kind} moved nothing: {kinds:?}"
        );
    }
}
