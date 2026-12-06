//! What track A1 (containers in the app) added to the control protocol, all additive (the protocol number stays
//! 1): a running container's `idle_since_ms` and `connections`, and the engine's `warm_secs`. A line an older
//! engine writes still reads, and a view without the new fields writes the bytes it wrote before.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_containers_proto::control::{ContainerView, EngineView};
use doze_containers_proto::wire::{decode, encode};

fn line<T: serde::Serialize>(value: &T) -> String {
    String::from_utf8(encode(value).unwrap())
        .unwrap()
        .trim_end()
        .to_owned()
}

const OLD_ENGINE: &str = r#"{"vm":"awake","footprint_bytes":7,"running":1,"version":"0.1.0"}"#;

fn container(extra: &str) -> String {
    let digest = format!("sha256:{}", "cd".repeat(32));
    format!(
        r#"{{"id":"a","name":"web","image":"nginx","image_digest":"{digest}","phase":"running","created_ms":1,"request":{{}},"sleep":{{"rule":"after","idle_secs":300}}{extra}}}"#
    )
}

#[test]
fn an_older_engines_lines_read_without_the_new_fields_and_write_back_the_same() {
    let engine: EngineView = decode(OLD_ENGINE.as_bytes()).unwrap();
    assert_eq!(engine.warm_secs, None);
    assert_eq!(line(&engine), OLD_ENGINE);
    let old = container("");
    let c: ContainerView = decode(old.as_bytes()).unwrap();
    assert_eq!((c.idle_since_ms, c.connections), (None, None));
    let written = line(&c);
    assert!(!written.contains("idle_since_ms") && !written.contains("connections"));
    assert_eq!(decode::<ContainerView>(written.as_bytes()).unwrap(), c);
}

#[test]
fn a_container_says_since_when_it_is_idle_and_how_many_connections_it_has() {
    let new = container(r#","idle_since_ms":1796374800000,"connections":2"#);
    let c: ContainerView = decode(new.as_bytes()).unwrap();
    assert_eq!(
        (c.idle_since_ms, c.connections),
        (Some(1_796_374_800_000), Some(2))
    );
    assert!(line(&c).ends_with(r#""idle_since_ms":1796374800000,"connections":2}"#));
    // No connection is a count, not an absence: it is written.
    let none: ContainerView = decode(container(r#","connections":0"#).as_bytes()).unwrap();
    assert_eq!(none.connections, Some(0));
    assert!(line(&none).ends_with(r#""connections":0}"#));
}

#[test]
fn the_engine_says_its_warm_window() {
    let new =
        r#"{"vm":"awake","footprint_bytes":7,"running":1,"version":"0.1.0","warm_secs":1800}"#;
    let engine: EngineView = decode(new.as_bytes()).unwrap();
    assert_eq!(engine.warm_secs, Some(1800));
    assert_eq!(line(&engine), new);
}
