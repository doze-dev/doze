//! `rest.rs` against the scripted engine: what an idle sleep asks, and which of the engine's events end a use.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::reset_tests::{Scratch, planner};
use super::truth_run::follow_once;
use super::{Containers, engine, rest, run};
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const HELLO: &str = r#"{"hello": {"proto": 1, "version": "0.1.11"}}"#;
const NAME: &str = "shop-db";
const SHOP: &str = "container \"db\" {\n  image = \"postgres:18\"\n  port = 5432\n}\n";
const BY: &str = "a command run in it has not ended";

fn view() -> Value {
    json!({"ok": {"container": {"id": "5ea7", "name": NAME, "image": "postgres:18", "image_digest":
        "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": "asleep",
        "created_ms": 1, "request": {}, "sleep": {"rule": "never"}}}})
}

fn err(code: &str, message: &str) -> Value {
    json!({"err": {"code": code, "message": message}})
}

#[test]
fn only_a_use_the_engine_names_keeps_it_awake() {
    let rows = [
        ("slept", view(), None),
        ("in use", err("in-use", BY), Some(BY)),
        ("asleep already", err("unchanged", "asleep already"), None),
        ("not running", err("conflict", "not running"), None),
        (
            "an engine without the op",
            err("invalid", "unknown variant `container.sleep`"),
            None,
        ),
        ("a failure", err("internal", "the agent is gone"), None),
    ];
    for (case, frame, by) in rows {
        let s = Scratch::new("rest");
        let line = json!({"on": "container.sleep", "frames": [frame]}).to_string();
        let fake = FakeEngine::start(&s.0.join("run"), &format!("{HELLO}\n{line}")).unwrap();
        assert_eq!(rest::ask(fake.socket(), NAME).as_deref(), by, "{case}");
        let seen = fake.seen().join("\n");
        assert!(seen.contains(r#""if_unused":true"#), "{case}: {seen}");
    }
    let s = Scratch::new("rest-none");
    assert_eq!(rest::ask(&s.0.join("none.sock"), NAME), None);
}

/// The stop of its process, which a person's sleep and a down come to, asks it without the word.
#[test]
fn a_stop_does_not_ask_who_uses_it() {
    let s = Scratch::new("rest-stop");
    let line = json!({"on": "container.sleep", "frames": [view()]}).to_string();
    let fake = FakeEngine::start(&s.0.join("run"), &format!("{HELLO}\n{line}")).unwrap();
    run::sleep_it(fake.socket(), NAME).unwrap();
    let seen = fake.seen().join("\n");
    assert!(seen.contains("container.sleep") && !seen.contains("if_unused"));
}

/// The end of a command somebody ran in it ends a use, and so may any news of it; not the end of the engine's own
/// check, nor of a command in another container.
#[test]
fn a_use_ends_with_a_command_run_in_it() {
    let s = Scratch::new("rest-events");
    let events = json!({"on": "events", "frames": [{"ok": {"done": {}}}]}).to_string();
    let fake = FakeEngine::start(&s.0.join("run"), &format!("{HELLO}\n{events}")).unwrap();
    let p = planner(&s.0, SHOP);
    assert_eq!(
        (p.want.container.as_str(), p.socket()),
        (NAME, fake.socket())
    );
    *p.ready.lock().unwrap() = Some(engine::Prepared {
        id: "5ea7".into(),
        private: crate::container::request::Private::at(1),
    });
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let mut ended = p.uses_ended.subscribe();
    let all = Containers::new(vec![p.clone()]);
    let socket = fake.socket().to_owned();
    let _follows = std::thread::spawn(move || follow_once(&socket, &all, &tx));
    let until = Instant::now() + Duration::from_secs(10);
    while fake.open("events") == 0 {
        assert!(Instant::now() < until, "the events stream");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(ended.has_changed().unwrap(), "one may have ended unheard");
    ended.borrow_and_update();
    let exited = |container: Option<&str>| {
        let mut e =
            json!({"seq": 1, "at_ms": 1, "event": "exec-exited", "stream": "x-1", "exit_code": 0});
        if let Some(id) = container {
            e["container"] = json!(id);
        }
        e
    };
    let mut news = view()["ok"]["container"].clone();
    (news["event"], news["seq"], news["at_ms"]) = (json!("container"), json!(2), json!(1));
    let rows = [
        (exited(None), false),
        (exited(Some("another")), false),
        (exited(Some("5ea7")), true),
        (news, true),
    ];
    for (event, ends) in rows {
        assert_eq!(fake.push("events", &json!({"event": event})), 1);
        let until = Instant::now() + Duration::from_millis(if ends { 10_000 } else { 200 });
        while !ended.has_changed().unwrap() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(ended.has_changed().unwrap(), ends, "{event}");
        ended.borrow_and_update();
    }
}

/// More containers fall asleep at once than the daemon has threads that serve commands, and the engine takes its time with
/// each: the threads stay free for who asks something else.
#[test]
fn many_that_fall_asleep_hold_up_nobody() {
    use doze_engine::rest::Rest as _;
    const MANY: usize = 6;
    let s = Scratch::new("rest-many");
    let fake = FakeEngine::start(&s.0.join("run"), HELLO).unwrap();
    fake.hold("container.sleep");
    let p = planner(&s.0, SHOP);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        for _ in 0..MANY {
            let p = p.clone();
            tokio::spawn(async move { p.rest().await.is_some() });
        }
        let until = Instant::now() + Duration::from_secs(10);
        while fake
            .ops()
            .iter()
            .filter(|op| *op == "container.sleep")
            .count()
            < MANY
        {
            assert!(Instant::now() < until, "{:?}", fake.ops());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let other = tokio::task::spawn_blocking(|| ());
        let other = tokio::time::timeout(Duration::from_secs(2), other).await;
        assert!(other.is_ok(), "nobody is served");
    });
    rt.shutdown_background();
}
