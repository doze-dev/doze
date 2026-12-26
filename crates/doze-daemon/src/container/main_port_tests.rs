//! Which containers are ready by their main port alone, and what is made of the engine's word on the others.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::super::ports_tests::{PLAIN, WEB, folder, of};
use super::Decides;
use crate::container::truth::{Heard, Seen};
use doze_containers_proto::control::ContainerView;
use serde_json::{Value, json};

#[test]
fn the_main_port_decides_unless_the_block_says_what_ready_is() {
    let dir = folder("decides");
    let udp =
        "  image = \"dns\"\n  port = 53\n  protocol = \"udp\"\n  port \"web\" { port = 8080 }\n";
    for (body, want) in [
        (PLAIN.to_owned(), Decides::Engine),
        (format!("{PLAIN}{WEB}"), Decides::Port(5672)),
        (
            format!("{PLAIN}{WEB}  ready = tcp()\n"),
            Decides::Port(5672),
        ),
        (
            format!("{PLAIN}{WEB}  ready = http(\"/up\")\n"),
            Decides::Engine,
        ),
        (
            format!("{PLAIN}{WEB}  ready = exec(\"up\")\n"),
            Decides::Engine,
        ),
        (udp.to_owned(), Decides::Running),
    ] {
        assert_eq!(Decides::of(&of(&dir, &body).0), want, "{body}");
    }
}

fn view(state: &str, listening: Value) -> ContainerView {
    serde_json::from_value(
        json!({"id": "5ea7", "name": "shop-queue", "image": "rabbitmq:4",
        "image_digest": format!("sha256:{}", "b".repeat(64)), "phase": "running",
        "created_ms": 1, "request": {}, "sleep": {"rule": "never"}, "listening": listening,
        "ready": {"state": state, "probe": "ports 5672 and 15672", "within_ms": 120_000}}),
    )
    .unwrap()
}

#[test]
fn a_port_beside_it_that_does_not_listen_makes_no_container_late() {
    let rows = [
        (Decides::Port(5672), "not-ready", json!([5672]), Seen::Awake),
        (Decides::Port(5672), "not-ready", json!([15672]), Seen::Late),
        // What its last run listened on says nothing yet.
        (
            Decides::Port(5672),
            "starting",
            json!([5672]),
            Seen::Starting,
        ),
        (Decides::Engine, "not-ready", json!([5672]), Seen::Late),
        (Decides::Running, "starting", json!([]), Seen::Awake),
        (Decides::Running, "not-ready", json!([]), Seen::Awake),
    ];
    for (decides, state, listening, want) in rows {
        let v = view(state, listening);
        let heard = decides.heard(Heard::of_view(Some(&v)), Some(&v));
        assert_eq!(heard.seen, want, "{decides:?} {state}");
        assert_eq!(heard.late.is_some(), want == Seen::Late);
    }
    let gone = Decides::Running.heard(Heard::of_view(None), None);
    assert_eq!(gone.seen, Seen::Gone);
}

/// The engine's list ends at its 64th port, and nothing is known of a higher one.
#[test]
fn a_port_past_the_end_of_a_full_list_counts_as_listening() {
    let list = |n: u16| json!((1000..1000 + n).collect::<Vec<_>>());
    for (n, port, shut) in [
        (64, 5672, None),
        (63, 5672, Some(5672)),
        (64, 900, Some(900)),
        (64, 1010, None),
    ] {
        let v = view("ready", list(n));
        assert_eq!(Decides::Port(port).shut(&v), shut, "{n} listed, {port}");
    }
}

/// The engine calls it ready with any port. One that was late stays late for its main port, and one that was ready is not
/// made late by a list that may be old.
#[test]
fn another_port_makes_a_late_one_not_ready_and_no_ready_one_late() {
    let ready = |main_shut| Heard {
        main_shut,
        ..Heard::from(Seen::Awake)
    };
    let late = Heard::of_view(Some(&view("not-ready", json!([]))));
    let still = ready(Some(5672)).after(&late);
    assert_eq!(still.seen, Seen::Late);
    assert_eq!(still.late.unwrap().why, "port 5672 does not listen");
    assert_eq!(ready(None).after(&late).seen, Seen::Awake);
    assert_eq!(ready(Some(5672)).after(&ready(None)).seen, Seen::Awake);
}
