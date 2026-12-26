//! Which port is said to be opened by nothing.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::{remark, shut};
use crate::container::request::Beside;
use doze_config::model::Transport;
use serde_json::{Value, json};

fn named(state: &str, phase: &str, listening: Value) -> Vec<String> {
    let v = json!({"id": "5ea7", "name": "shop-queue", "image": "rabbitmq:4",
        "image_digest": format!("sha256:{}", "b".repeat(64)), "phase": phase,
        "created_ms": 1, "request": {}, "sleep": {"rule": "never"}, "listening": listening,
        "ready": {"state": state, "probe": "port 5672 or 15672", "within_ms": 120_000}});
    let port = |name: &str, inside, protocol| Beside {
        name: name.into(),
        inside,
        protocol,
    };
    let all = [
        port("web", 15672, Transport::Tcp),
        port("dns", 53, Transport::Udp),
    ];
    let shut = shut(&serde_json::from_value(v).unwrap(), &all);
    shut.iter().map(|b| remark("queue", b)).collect()
}

/// Of a UDP port nobody can tell, and a container that is not up says nothing.
#[test]
fn a_port_that_nothing_opens_is_named_with_what_to_do() {
    assert_eq!(
        named("ready", "running", json!([5672])),
        [
            "queue is up, but nothing listens on its port 15672: take port \"web\" out of doze.hcl, or use an image that opens it"
        ]
    );
    for (state, phase, listening) in [
        ("ready", "running", json!([5672, 15672])),
        ("ready", "running", Value::Null),
        ("starting", "running", json!([])),
        ("not-ready", "running", json!([])),
        ("ready", "asleep", json!([5672])),
    ] {
        let said = named(state, phase, listening);
        assert!(said.is_empty(), "{state} {phase}: {said:?}");
    }
}
