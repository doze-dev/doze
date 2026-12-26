//! What a start that takes long is said to wait for, from what the engine says of the container.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::awaited;
use serde_json::{Value, json};

fn says(state: &str, probe: &str, listening: Value) -> Option<String> {
    let mut v = json!({"id": "5ea7", "name": "shop-queue", "image": "rabbitmq:4",
        "image_digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": "running",
        "created_ms": 1, "request": {}, "sleep": {"rule": "never"},
        "ready": {"state": state, "probe": probe, "within_ms": 120_000}});
    v["listening"] = listening;
    awaited(&serde_json::from_value(v).unwrap())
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
