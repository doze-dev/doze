//! When a container is asked to end that has only just started, against the scripted engine.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::container::engine::{connect, stop_if, stop_old};
use crate::container::run::sleep_since;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::path::PathBuf;

const NAME: &str = "shop-db";

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The container, which began `ago` milliseconds before now; `ready`: what is probed, and where that is.
fn began(ago: u64, phase: &str, ready: Option<(&str, &str)>) -> Value {
    let ready =
        ready.map(|(probe, state)| json!({"state": state, "probe": probe, "within_ms": 60000}));
    json!({"id": "5ea7", "name": NAME, "image": "postgres:18", "image_digest":
        "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": phase,
        "created_ms": 1, "started_ms": now_ms() - ago, "request": {}, "sleep": {"rule": "never"},
        "ready": ready})
}

/// An engine that answers each look with the next of `looks`, and then with the last again.
fn engine(tag: &str, looks: &[Value]) -> (Scratch, FakeEngine) {
    let dir = std::env::temp_dir().join(format!("dzfm-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let line = |op: &str, repeat: bool, c: &Value| {
        json!({"on": op, "repeat": repeat, "frames": [{"ok": {"container": c}}]}).to_string()
    };
    let mut all = vec![json!({"hello": {"proto": 1, "version": "0.1.11"}}).to_string()];
    all.extend(looks.iter().map(|l| line("container.inspect", false, l)));
    for op in [
        "container.inspect",
        "container.stop",
        "container.sleep",
        "container.remove",
    ] {
        all.push(line(op, true, looks.last().unwrap()));
    }
    let fake = FakeEngine::start(&dir.join("run"), &all.join("\n")).unwrap();
    (Scratch(dir), fake)
}

/// How long it was waited for in milliseconds, and how often the engine was asked.
fn waited(tag: &str, first: &Value, looks: &[Value]) -> (u128, usize) {
    let (_s, fake) = engine(tag, looks);
    let mut c = connect(fake.socket()).unwrap();
    let v = serde_json::from_value(first.clone()).unwrap();
    let from = Instant::now();
    over(&mut c, &v);
    (from.elapsed().as_millis(), fake.ops().len())
}

const PROBED: &str = "exec pg_isready";

#[test]
fn one_that_runs_for_a_while_or_is_ready_or_does_not_run_is_asked_at_once() {
    for (tag, v) in [
        ("old", began(2_000, "running", Some((PROBED, "starting")))),
        ("ready", began(1, "running", Some((PROBED, "ready")))),
        ("asleep", began(1, "asleep", None)),
        ("exited", began(1, "exited", None)),
    ] {
        assert_eq!(waited(tag, &v, std::slice::from_ref(&v)).1, 0, "{tag}");
    }
}

#[test]
fn a_young_one_is_waited_for_until_it_is_ready_or_ended() {
    let starts = began(1, "running", Some((PROBED, "starting")));
    for (tag, then) in [
        ("then-ready", began(1, "running", Some((PROBED, "ready")))),
        ("then-ended", began(1, "exited", None)),
    ] {
        let (ms, asked) = waited(tag, &starts, &[starts.clone(), then]);
        assert_eq!(asked, 2, "{tag}");
        assert!(ms < 1_000, "{tag}: {ms}");
    }
}

/// A container with nothing to be ready by is ready from its first moment, which says nothing of its program.
#[test]
fn one_that_names_no_probe_is_given_the_time() {
    let v = began(1_600, "running", Some((NOTHING, "ready")));
    let (ms, _) = waited("no-probe", &v, std::slice::from_ref(&v));
    assert!((300..1_500).contains(&ms), "{ms}");
}

/// Every way in which the daemon ends a container: it looks until the container is ready, and asks then.
#[test]
fn whoever_ends_it_waits_for_that() {
    let starts = began(1, "running", Some((PROBED, "starting")));
    let ready = began(1, "running", Some((PROBED, "ready")));
    let looks = [starts.clone(), starts.clone(), ready];
    type End = fn(&std::path::Path, &Value) -> Result<(), String>;
    let ends: [(&str, End, &str); 3] = [
        (
            "sleep",
            |s, v| sleep_since(s, NAME, v["started_ms"].as_u64()),
            "container.sleep",
        ),
        (
            "stop",
            |s, _| stop_if(s, NAME, None, |_| true),
            "container.stop",
        ),
        (
            "old",
            |s, v| stop_old(&mut connect(s)?, serde_json::from_value(v.clone()).unwrap()),
            "container.stop",
        ),
    ];
    for (tag, end, asks) in ends {
        let (_s, fake) = engine(&format!("end-{tag}"), &looks);
        end(fake.socket(), &starts).unwrap();
        let ops = fake.ops();
        let asked = ops.iter().position(|o| o == asks);
        assert_eq!(asked, Some(3), "{tag}: {ops:?}");
    }
}

/// `doze down --now` names a time, and kills when that is over: it asks at once.
#[test]
fn a_hurried_stop_does_not_wait() {
    let starts = began(1, "running", Some((PROBED, "starting")));
    let (_s, fake) = engine("hurry", &[starts]);
    stop_if(fake.socket(), NAME, Some(2), |_| true).unwrap();
    assert_eq!(fake.ops(), ["container.inspect", "container.stop"]);
}
