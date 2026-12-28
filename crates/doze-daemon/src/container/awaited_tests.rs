//! What a start that takes long is said to wait for, from what the engine says of the container.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::{Decides, awaited, watch};
use crate::container::ports_tests::{PLAIN, WEB, folder, of};
use doze_containers_client::fake::FakeEngine;
use doze_engine::elsewhere::Pace;
use doze_engine::ready::NotReady;
use serde_json::{Value, json};
use std::time::Duration;

/// (the block, where its program listens) → what ends the start; `None`: it goes on for its whole time.
#[tokio::test]
async fn a_start_ends_when_its_program_listens_on_another_port_for_good() {
    const MS: Duration = Duration::from_millis(1);
    let pace = Pace {
        every: 10 * MS,
        said: 20 * MS,
        sure: 60 * MS,
    };
    let wrong = "listens on 11211, not on 5672\nfix: write port = 11211 in its block";
    let several = "listens on 4369, 25672, not on 5672\nfix: write the one its clients use as port in its block";
    let web = format!("{PLAIN}{WEB}");
    let slow = format!("{PLAIN}  ready_timeout = \"5m\"\n");
    let asked = format!("{PLAIN}  ready = http(\"/up\")\n");
    let cases = [
        (PLAIN, json!([11211]), Some(wrong)),
        (PLAIN, json!([4369, 25672]), Some(several)),
        // Slow, and an engine that does not say.
        (PLAIN, json!([]), None),
        (PLAIN, Value::Null, None),
        (PLAIN, json!([5672, 11211]), None),
        // A port that a block of its own names is where it should be.
        (&web, json!([15672]), None),
        (&web, json!([11211, 15672]), Some(wrong)),
        // doze.hcl gives it more time, or says what ready is.
        (&slow, json!([11211]), None),
        (&asked, json!([11211]), None),
    ];
    for (n, (body, listening, want)) in cases.into_iter().enumerate() {
        let dir = folder(&format!("watch{n}"));
        let (block, _) = of(&dir, body);
        let view = json!({"id": "5".repeat(64), "name": "shop-queue", "image": "rabbitmq:4",
            "image_digest": format!("sha256:{}", "b".repeat(64)), "phase": "running", "created_ms": 1,
            "request": {}, "sleep": {"rule": "never"}, "listening": listening,
            "ready": {"state": "starting", "probe": "port 5672", "within_ms": 120_000}});
        let hello = r#"{"hello": {"proto": 1, "version": "0.1.10"}}"#;
        let line = json!({"on": "container.inspect", "repeat": true, "frames": [{"ok": {"container": view}}]});
        let fake = FakeEngine::start(&dir.join("run"), &format!("{hello}\n{line}")).unwrap();
        let its = watch(fake.socket().to_owned(), block, pace);
        // For ever is not waited for: long past the pace, with an answer that ends the wait at once.
        let most = if want.is_some() { 10_000 } else { 400 };
        let got = tokio::time::timeout(most * MS, its).await.ok();
        assert_eq!(
            got,
            want.map(|w| NotReady::Late(w.into())),
            "{body} {listening}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn says(state: &str, probe: &str, listening: Value) -> Option<String> {
    let mut v = json!({"id": "5ea7", "name": "shop-queue", "image": "rabbitmq:4",
        "image_digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": "running",
        "created_ms": 1, "request": {}, "sleep": {"rule": "never"},
        "ready": {"state": state, "probe": probe, "within_ms": 120_000}});
    v["listening"] = listening;
    awaited(&serde_json::from_value(v).unwrap(), Decides::Engine)
}

#[test]
fn the_port_that_does_not_listen_is_named_and_the_others_are_not() {
    let rows = [
        (
            "ports 5672 and 15672",
            json!([5672, 15692]),
            "port 15672 to listen",
        ),
        (
            "ports 5672 and 15672",
            json!([]),
            "ports 5672, 15672 to listen",
        ),
        // Not looked at yet, or an engine that does not say.
        ("port 5432", Value::Null, "port 5432 to listen"),
        ("port 5432", json!([5432]), "port 5432 to answer"),
        // One of them is enough.
        ("port 80 or 443", json!([]), "port 80 or 443 to listen"),
        (
            "exec pg_isready",
            json!([5432]),
            "its check to pass (exec pg_isready)",
        ),
    ];
    for (probe, listening, want) in rows {
        assert_eq!(says("starting", probe, listening).unwrap(), want, "{probe}");
    }
    assert_eq!(says("ready", "port 5432", json!([5432])), None);
    assert_eq!(
        says("not-ready", "port 5432", json!([])),
        None,
        "its end says it"
    );
}

/// Of one whose main port decides, that port and no other.
#[test]
fn only_the_port_that_decides_is_waited_for() {
    let v = |state: &str| {
        serde_json::from_value(
            json!({"id": "5ea7", "name": "shop-queue", "image": "rabbitmq:4",
            "image_digest": format!("sha256:{}", "b".repeat(64)), "phase": "running",
            "created_ms": 1, "request": {}, "sleep": {"rule": "never"}, "listening": [],
            "ready": {"state": state, "probe": "port 5672 or 15672", "within_ms": 120_000}}),
        )
        .unwrap()
    };
    let port = Decides::Port(5672);
    assert_eq!(
        awaited(&v("starting"), port).unwrap(),
        "port 5672 to listen"
    );
    assert_eq!(awaited(&v("ready"), port), None);
    assert_eq!(awaited(&v("starting"), Decides::Running), None);
}
