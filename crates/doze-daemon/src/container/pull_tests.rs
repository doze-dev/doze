//! A pull against the scripted engine: what is said while it goes on, and an engine that hangs.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::container::reset_tests::{DB, HERE, Scratch, planner, start};
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;

/// The engine is greeted each second, and given up when it greets back nobody for two.
const SOON: Watch = Watch {
    every: Duration::from_secs(1),
    within: Duration::from_millis(100),
    stuck: Duration::from_secs(2),
};

const MB: u64 = 1024 * 1024;

fn step(mut step: Value) -> Value {
    step["event"] = "pull".into();
    step["seq"] = 1.into();
    step["at_ms"] = 1.into();
    json!({"event": step})
}

fn layer(n: u8, state: &str) -> Value {
    step(
        json!({"step": "layer", "digest": format!("sha256:{}", format!("{n:02x}").repeat(32)),
        "state": state, "done_bytes": 1}),
    )
}

fn fetching(n: u8, done_bytes: u64) -> Value {
    let mut said = layer(n, "fetching");
    said["event"]["done_bytes"] = done_bytes.into();
    said
}

/// A pull of `ollama/ollama` that is open, and what it says.
fn pulling(
    tag: &str,
) -> (
    Scratch,
    FakeEngine,
    JoinHandle<Result<(), String>>,
    Receiver<String>,
) {
    let s = Scratch::new(tag);
    let open = json!({"on": "image.pull", "frames": [{"ok": {"done": {}}}]}).to_string();
    let fake = start(&s.0, &[open]);
    let (tx, said) = channel();
    let at = fake.socket().to_owned();
    let p = planner(&s.0, &DB.replace("postgres:17", "ollama/ollama"));
    let pull = std::thread::spawn(move || {
        let mut c = crate::container::engine::connect(&at)?;
        let says = |line| tx.send(line).unwrap();
        watched(&mut c, &at, &p.want, (SOON, says)).map(drop)
    });
    while fake.open("image.pull") == 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    (s, fake, pull, said)
}

/// An older engine says nothing of a large layer until it is there, for longer than an engine that hangs is waited for.
#[test]
fn a_pull_says_how_far_it_is_and_is_not_given_up_while_the_engine_is_there() {
    let (_s, fake, pull, said) = pulling("pullsays");
    let next = || said.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(next(), "pulling ollama/ollama · finding it");
    fake.push(
        "image.pull",
        &step(json!({"step": "resolved", "layers": 3, "bytes": 2560 * MB})),
    );
    assert_eq!(
        next(),
        "pulling ollama/ollama · downloading 3 layers, 2.5 GB"
    );
    fake.push("image.pull", &layer(1, "done"));
    fake.push("image.pull", &layer(2, "done"));
    assert_eq!(next(), "pulling ollama/ollama · 1 of 3 layers");
    assert_eq!(next(), "pulling ollama/ollama · 2 of 3 layers");
    std::thread::sleep(SOON.stuck * 2);
    assert!(!pull.is_finished());
    fake.push(
        "image.pull",
        &step(
            json!({"step": "ready", "digest": format!("sha256:{}", "b".repeat(64)), "references": ["ollama/ollama"],
            "platform": {"os": "linux", "architecture": HERE}, "unique_bytes": 1, "shared_bytes": 0, "pulled_ms": 1}),
        ),
    );
    fake.push("image.pull", &json!({"end": {}}));
    pull.join().unwrap().unwrap();
}

/// The engine counts twice a second for each layer: who waits is told when the line is another one.
#[test]
fn a_pull_says_each_line_once() {
    let (_s, fake, pull, said) = pulling("pullonce");
    let resolved = step(json!({"step": "resolved", "layers": 2, "bytes": 90 * MB}));
    fake.push("image.pull", &resolved);
    let count = |n, b| fake.push("image.pull", &fetching(n, b));
    count(1, 0);
    count(2, 0);
    count(1, 20 * MB);
    count(1, 20 * MB + 1);
    count(1, 20 * MB + 2);
    count(2, 11 * MB);
    let no = json!({"err": {"code": "registry", "message": "the line broke", "hint": "try again"}});
    fake.push("image.pull", &no);
    let why = pull.join().unwrap().unwrap_err();
    assert_eq!(why, "pulling ollama/ollama: the line broke\nfix: try again");
    let said: Vec<String> = said.iter().collect();
    let line = |l: &str| format!("pulling ollama/ollama · {l}");
    let all = [
        "finding it",
        "downloading 2 layers, 90 MB",
        "20 of 90 MB",
        "31 of 90 MB",
    ];
    assert_eq!(said, all.map(line));
}

#[test]
fn a_pull_of_an_engine_that_hangs_is_given_up() {
    let (_s, fake, pull, _said) = pulling("pullhangs");
    fake.hold("hello");
    let why = pull.join().unwrap().unwrap_err();
    assert!(why.contains("pulling ollama/ollama"), "{why}");
    assert!(
        why.contains("the containers engine has not answered for 2s"),
        "{why}"
    );
}
