//! An engine that pauses, on the scripted one: who gives up soon decides nothing for whoever has more patience.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use doze_containers_client::fake::FakeEngine;
use doze_containers_client::patience::Kept;
use serde_json::json;

const HELLO: &str = r#"{"hello": {"proto": 1, "version": "0.1.3"}}"#;

fn engine(tag: &str) -> (PathBuf, FakeEngine) {
    let dir = std::env::temp_dir().join(format!("dzs4-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let none = json!({"on": "container.inspect", "repeat": true,
        "frames": [{"err": {"code": "not-found", "message": "no such container"}}]});
    let fake = FakeEngine::start(&dir, &format!("{HELLO}\n{none}")).unwrap();
    (dir, fake)
}

fn silent(waited: Duration) -> Silent {
    let (pid, kept) = (Some(7), Kept::AsNeeded);
    Silent { pid, kept, waited }
}

/// The figures beside a row wait two seconds. An engine that is back after that is stopped in and woken as ever.
#[test]
fn a_pause_that_a_sample_gives_up_at_refuses_no_stop_and_no_wake() {
    let (dir, fake) = engine("pause");
    fake.hold("hello");
    assert!(usage(fake.socket()).is_none());
    fake.let_go("hello");
    stop_if_up(fake.socket(), "shop-db").unwrap();
    assert!(is_gone(fake.socket(), "5ea7").unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Only a look is spared a silence that somebody else waited out; an act asks for itself, and its greeting ends it for all.
#[test]
fn a_look_is_spared_a_known_silence_and_an_act_ends_it() {
    let (dir, fake) = engine("known");
    let at = fake.socket();
    was_silent(at, &silent(SAMPLE_WITHIN));
    assert!(connect_to_look(at).is_ok(), "nobody waited long enough");
    was_silent(at, &silent(LOOK_WITHIN));
    let why = connect_to_look(at).unwrap_err();
    assert!(why.contains("does not answer"), "{why}");
    stop_if_up(at, "shop-db").unwrap();
    assert!(connect_to_look(at).is_ok(), "it answers again");
    std::fs::remove_dir_all(dir).unwrap();
}
