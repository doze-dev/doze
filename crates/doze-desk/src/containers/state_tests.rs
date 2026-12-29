#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
use super::*;
use crate::containers::fixtures::{NOW, day, evening};
use doze_containers_client::control::ContainerPhase;
use doze_containers_client::control::EngineView;
use doze_containers_view::Container;
use serde_json::{Value, json};

fn event(seq: u64, at_ms: u64, mut kind: Value) -> Event {
    kind["seq"] = json!(seq);
    kind["at_ms"] = json!(at_ms);
    serde_json::from_value(kind).unwrap()
}

fn engine_event(seq: u64, at_ms: u64, vm: &str, step: Option<&str>) -> Event {
    event(
        seq,
        at_ms,
        json!({"event": "engine", "vm": vm, "step": step, "running": 0, "version": "0.1.2"}),
    )
}

#[test]
fn the_app_notes_when_a_wake_began_and_forgets_it_when_it_ends() {
    let mut s = evening();
    assert!(s.apply(&engine_event(1, NOW, "waking", Some("boot"))));
    assert_eq!(s.waking_since_ms, Some(NOW));
    assert!(s.apply(&engine_event(2, NOW + 210, "waking", Some("agent"))));
    assert_eq!(s.waking_since_ms, Some(NOW), "a step is not a new wake");
    assert!(s.apply(&engine_event(3, NOW + 431, "awake", None)));
    assert_eq!((s.waking_since_ms, s.next), (None, Some(4)));
    assert!(
        !s.apply(&engine_event(3, NOW + 431, "awake", None)),
        "the same view changes nothing"
    );
    let woke = event(
        4,
        NOW + 431,
        json!({"event": "wake", "cause": "control: engine.wake", "took_ms": 431}),
    );
    assert!(s.apply(&woke));
    assert_eq!(
        s.engine
            .as_ref()
            .unwrap()
            .last_wake
            .as_ref()
            .unwrap()
            .took_ms,
        431
    );
    assert!(!s.apply(&woke));
}

#[test]
fn a_container_is_put_in_its_place_measured_and_removed() {
    let mut s = evening();
    let mut db = s
        .containers
        .iter()
        .find(|c| c.name == "blog-db-1")
        .unwrap()
        .clone();
    let n = s.containers.len();
    db.phase = ContainerPhase::Running;
    let as_event = |c: &Container, seq| {
        let mut v = serde_json::to_value(&c.view).unwrap();
        v["event"] = json!("container");
        event(seq, NOW, v)
    };
    assert!(s.apply(&as_event(&db, 5)));
    assert!(!s.apply(&as_event(&db, 6)));
    assert_eq!(s.containers.len(), n);
    let stats = event(
        7,
        NOW,
        json!({"event": "stats", "containers": [{"id": db.id, "memory_bytes": 61u64 << 20, "cpu_usec": 1, "pids": 3}]}),
    );
    assert!(s.apply(&stats));
    assert!(!s.apply(&stats), "the same sample changes nothing");
    assert_eq!(
        s.containers
            .iter()
            .find(|c| c.id == db.id)
            .unwrap()
            .memory_bytes,
        Some(61 << 20)
    );
    let woke = event(
        8,
        NOW,
        json!({"event": "wake", "cause": "published port 5432", "took_ms": 702, "container": db.id}),
    );
    assert!(s.apply(&woke));
    assert_eq!(
        s.containers
            .iter()
            .find(|c| c.id == db.id)
            .unwrap()
            .last_wake
            .as_ref()
            .unwrap()
            .took_ms,
        702
    );
    assert!(s.apply(&event(
        9,
        NOW,
        json!({"event": "container-removed", "id": db.id})
    )));
    assert_eq!(s.containers.len(), n - 1);
    assert!(!s.unused());
}

#[test]
fn notices_stand_until_the_engine_takes_them_back_and_a_pull_is_followed() {
    let mut s = day();
    let notice = |cleared: bool| {
        event(
            10,
            NOW,
            json!({"event": "needs-you", "code": "host", "message": "search did not start: port 7700 is taken",
                   "kind": "port-taken", "subject": "abc", "cleared": cleared, "since_ms": NOW}),
        )
    };
    assert!(s.apply(&notice(false)));
    assert_eq!(s.notices.len(), 1);
    assert!(s.apply(&notice(true)));
    assert!(s.notices.is_empty());
    assert!(s.apply(&event(
        11,
        NOW,
        json!({"event": "pull", "step": "resolved", "layers": 6, "bytes": 1})
    )));
    assert_eq!(s.pull.as_ref().unwrap().pull.layers, 6);
    s.lost();
    assert_eq!(s.reach, Reach::Lost);
    assert!(EngineState::default().unused());
}

/// A new connection reads the engine's view first: its standing notices are taken from there.
#[test]
fn the_first_view_brings_the_notices_that_stand() {
    let mut s = EngineState::default();
    let v: EngineView = serde_json::from_value(json!({
        "vm": "failed", "running": 0, "version": "0.1.2",
        "needs_you": [{"code": "host", "message": "The containers engine could not wake, at boot: no disk", "kind": "wake-failed"}],
    }))
    .unwrap();
    s.set_engine(v, NOW);
    assert_eq!(s.notices.len(), 1);
}

/// What is kept beside the fold follows a new reading: another engine's containers bring none of the last one's figures,
/// and a pull it told of does not stand for ever.
#[test]
fn a_new_reading_keeps_only_what_is_of_the_containers_it_holds() {
    let mut s = evening();
    let (gone, kept) = (s.containers[0].id.clone(), s.containers[1].view.clone());
    let figures = |id: &str| -> doze_containers_client::control::StatsView {
        serde_json::from_value(
            json!({"containers": [{"id": id, "memory_bytes": 1, "cpu_usec": 0, "pids": 1}]}),
        )
        .unwrap()
    };
    s.meters.clear();
    s.measured(&figures(&gone), NOW);
    s.measured(&figures(&kept.id), NOW);
    s.known.pull = day().known.pull;
    let before = s.readings;
    s.lost();
    assert_eq!(s.still(before), Err(crate::containers::last_word::NOT_SENT));
    s.read_anew(
        Snapshot {
            engine: s.known.engine.clone().unwrap(),
            containers: vec![kept.clone()],
            images: Vec::new(),
            volumes: Vec::new(),
            disk: None,
            reclaimable: None,
        },
        NOW + 5,
    );
    assert_eq!((s.reach, s.heard_ms), (Reach::Connected, NOW + 5));
    assert_eq!(s.known.pull, None);
    let ids: Vec<&str> = s.meters.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, [kept.id.as_str()]);
    assert_eq!(
        (s.history.of(&gone).len(), s.history.of(&kept.id).len()),
        (0, 1)
    );
    assert_eq!(
        s.still(before),
        Err(crate::containers::last_word::READ_AGAIN)
    );
    assert_eq!(s.still(s.readings), Ok(()));
}
