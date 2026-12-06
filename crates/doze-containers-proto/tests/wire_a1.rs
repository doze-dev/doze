//! What track A1 (containers in the app) added to the control protocol, all additive (the protocol number stays
//! 1): a running container's `idle_since_ms` and `connections`, the engine's `warm_secs`, a pull's `reference`, and
//! three causes (`waking_for`, `stopped_by`, `slept_because`). A line an older
//! engine writes still reads, and a view without the new fields writes the bytes it wrote before.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use doze_containers_proto::control::{ContainerView, EngineView, PullProgress};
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

#[test]
fn a_pull_names_its_image_when_the_engine_says_it() {
    let old = r#"{"step":"resolved","layers":6,"bytes":43000000}"#;
    let p: PullProgress = decode(old.as_bytes()).unwrap();
    assert!(matches!(
        p,
        PullProgress::Resolved {
            reference: None,
            ..
        }
    ));
    assert_eq!(line(&p), old);
    let new = r#"{"step":"resolved","layers":6,"bytes":43000000,"reference":"redis:8"}"#;
    let p: PullProgress = decode(new.as_bytes()).unwrap();
    assert!(matches!(&p, PullProgress::Resolved { reference: Some(r), .. } if r == "redis:8"));
    assert_eq!(line(&p), new);
}

#[test]
fn the_three_causes_are_absent_until_an_engine_sends_them() {
    let c: ContainerView = decode(container("").as_bytes()).unwrap();
    assert_eq!(
        (c.waking_for.as_deref(), c.stopped_by.as_deref()),
        (None, None)
    );
    assert!(!line(&c).contains("waking_for") && !line(&c).contains("stopped_by"));
    let c: ContainerView =
        decode(container(r#","waking_for":"connect :5432","stopped_by":"docker stop""#).as_bytes())
            .unwrap();
    assert_eq!(c.waking_for.as_deref(), Some("connect :5432"));
    assert_eq!(c.stopped_by.as_deref(), Some("docker stop"));
    assert!(line(&c).ends_with(r#""waking_for":"connect :5432","stopped_by":"docker stop"}"#));
    let e: EngineView = decode(OLD_ENGINE.as_bytes()).unwrap();
    assert_eq!(e.slept_because, None);
    let new = r#"{"vm":"asleep","footprint_bytes":0,"running":0,"version":"0.1.0","slept_because":"memory was short"}"#;
    let e: EngineView = decode(new.as_bytes()).unwrap();
    assert_eq!(e.slept_because.as_deref(), Some("memory was short"));
    assert_eq!(line(&e), new);
}
