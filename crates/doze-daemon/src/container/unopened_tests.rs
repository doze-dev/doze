//! Which port is said to be opened by nothing, and the time each has.
#![allow(clippy::unwrap_used)]

use super::Time;
use crate::container::request::Beside;
use crate::container::unopened_run::shut;
use doze_config::model::Transport;
use serde_json::{Value, json};

fn named(listening: Value) -> Vec<u16> {
    let v = json!({"id": "5ea7", "name": "shop-queue", "image": "rabbitmq:4",
        "image_digest": format!("sha256:{}", "b".repeat(64)), "phase": "running",
        "created_ms": 1, "request": {}, "sleep": {"rule": "never"}, "listening": listening});
    let port = |name: &str, inside, protocol| Beside {
        name: name.into(),
        inside,
        protocol,
    };
    let all = [
        port("web", 15672, Transport::Tcp),
        port("dns", 53, Transport::Udp),
    ];
    shut(&serde_json::from_value(v).unwrap(), &all)
}

/// Of a UDP port nobody can tell, and an engine that says nothing of the ports is not taken at its silence.
#[test]
fn a_port_that_nothing_opens_is_named() {
    assert_eq!(named(json!([5672])), [15672]);
    assert!(named(json!([5672, 15672])).is_empty());
    assert!(named(Value::Null).is_empty());
}

/// The time of one coming up says nothing of the next.
#[test]
fn each_coming_up_has_its_own_time() {
    let t = Time::default();
    let first = t.begins().unwrap();
    assert!(t.begins().is_none(), "one waits");
    t.is_down();
    assert!(!t.runs(first) && !t.ends(first) && !t.is_over());
    let second = t.begins().unwrap();
    assert!(!t.ends(first) && t.runs(second));
    assert!(t.ends(second) && t.is_over() && t.begins().is_none());
    t.is_down();
    assert!(!t.is_over());
    assert!(t.to_log() && !t.to_log());
}
