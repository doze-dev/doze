#![allow(clippy::unwrap_used)]
use super::*;
use doze_containers_view::problem::codes;
use serde_json::json;

fn publishing(name: &str, phase: &str, host: u16) -> Container {
    serde_json::from_value::<doze_containers_client::control::ContainerView>(json!({
        "id": format!("{name:0<64}"), "name": name, "image": "postgres", "phase": phase,
        "image_digest": format!("sha256:{}", "ab".repeat(32)),
        "created_ms": 1, "sleep": {"rule": "default"},
        "request": {"ports": [{"host_port": {"Fixed": host}, "container_port": 5432, "protocol": "Tcp"}]},
    }))
    .unwrap()
    .into()
}

fn refused() -> Problem {
    Problem::new(
        codes::BUG,
        "Bind for 0.0.0.0:5432 failed: port is already allocated",
    )
}

#[test]
fn a_taken_port_names_who_has_it_and_a_port_nothing_publishes() {
    let made = publishing("new", "created", 5432);
    let others = [
        publishing("db", "asleep", 5432),
        publishing("spare", "exited", 5433),
        made.clone(),
    ];
    let p = said(refused(), &made, &others, false, &Invocation::DZC);
    assert_eq!(p.message, "0.0.0.0:5432 is taken already, by db");
    assert_eq!(
        p.fix.as_deref(),
        Some("dzc rm new   (then run it with -p 5434:5432)")
    );
}

#[test]
fn a_port_something_else_on_the_machine_has_is_said_without_a_holder() {
    let made = publishing("new", "created", 5432);
    let p = said(refused(), &made, &[], true, &Invocation::DZC);
    assert_eq!(p.message, "0.0.0.0:5432 is taken already");
    assert_eq!(p.fix.as_deref(), Some("run it again with -p 5433:5432"));
}

#[test]
fn a_taken_port_is_read_from_either_wording() {
    let engine = "failed to set up container networking: driver failed programming external connectivity \
                  on endpoint web (14ef): failed to bind host port 127.0.0.1:38092/tcp: address already in use";
    assert_eq!(taken_port(engine), Some("127.0.0.1:38092"));
    let other = "Bind for 0.0.0.0:80 failed: port is already allocated";
    assert_eq!(taken_port(other), Some("0.0.0.0:80"));
    assert_eq!(taken_port("no such image"), None);
}
