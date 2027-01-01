//! What who waits for a port finds out, against the scripted engine: at once, though the engine's own list is old.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::super::first_port::tests::{CHECK, began, its, mark};
use super::super::reset_tests::*;
use super::*;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::sync::Arc;

const HEAD: &str = "  sl  local_address rem_address   st tx_queue rx_queue\r\n";
/// 5432 (0x1538) on every address, as the kernel has it.
const OPEN: &str = "   0: 00000000:1538 00000000:0000 0A 00000000:00000000\r\n";

fn stream(said: &str) -> [String; 2] {
    let ticket = json!({"ok": {"stream": "A"}});
    let list = json!({"on": "stream", "when": {"stream": "A"}, "repeat": true, "raw": said});
    [always("container.exec", &ticket), list.to_string()]
}

/// An engine whose own list is empty, and `more`. The first of `runs` are shown once each, the last from then on.
fn engine_with(s: &Scratch, runs: &[u64], more: &[String]) -> FakeEngine {
    let shows = |at: &u64| its("running", *at, "ready", Some(&[]));
    let (last, first) = runs.split_last().unwrap();
    let once = |at: &u64| json!({"on": "container.inspect", "frames": [shows(at)]}).to_string();
    let mut lines: Vec<String> = first.iter().map(once).collect();
    lines.push(always("container.inspect", &shows(last)));
    lines.extend_from_slice(more);
    start(&s.0, &lines)
}

/// Awake by its check, and its port shut as far as the engine says.
fn waits(s: &Scratch) -> Arc<ContainerPlanner> {
    let p = began(s, CHECK, true);
    let _fake = engine_with(s, &[5], &[]);
    p.began.passed.store(true, Ordering::Relaxed);
    p.is_awake_by_its_check();
    assert!(p.is_at_work().is_some());
    p
}

fn asked(fake: &FakeEngine, op: &str) -> usize {
    fake.ops().iter().filter(|o| *o == op).count()
}

#[test]
fn the_list_of_the_kernel_is_read() {
    let line = |at: &str, state: &str| format!("{HEAD}   0: {at}:1538 0:0000 {state} 0:0\n");
    let v6 = "0".repeat(32);
    let rows = [
        ("00000000", "0A", true),
        ("0400A8C0", "0A", true),
        (v6.as_str(), "0A", true),
        ("0000000000000000FFFF0000040011AC", "0A", true),
        // Connections, not one that listens.
        ("00000000", "01", false),
        ("0100007F", "0A", false),
        ("0B00007F", "0A", false),
        ("00000000000000000000000001000000", "0A", false),
        ("0000000000000000FFFF00000100007F", "0A", false),
    ];
    for (at, state, open) in rows {
        let all = ports(&line(at, state)).unwrap();
        assert_eq!(all.contains(&5432), open, "{at} {state}");
        assert_eq!(all.len(), usize::from(open));
    }
    assert_eq!(ports(HEAD), Some(BTreeSet::new()));
    for no_list in ["", "exec: \"cat\": executable file not found in $PATH"] {
        assert_eq!(ports(no_list), None);
    }
}

/// And once it is over nothing is asked any more, nor before its check has passed.
#[test]
fn the_port_is_found_open_before_the_engine_looks() {
    let s = Scratch::new("fl-open");
    let p = waits(&s);
    let fake = engine_with(&s, &[5], &stream(&format!("{HEAD}{OPEN}")));
    p.began.passed.store(false, Ordering::Relaxed);
    p.looks_now();
    assert_eq!(fake.ops().len(), 0);
    p.began.passed.store(true, Ordering::Relaxed);
    p.looks_now();
    assert_eq!(p.is_at_work(), None);
    assert!(mark(&p).settled);
    let all = fake.ops().len();
    p.began.looked.lock().unwrap().at = None;
    p.looks_now();
    assert_eq!(fake.ops().len(), all, "nobody waits for anything now");
}

#[test]
fn many_who_wait_share_a_look() {
    let s = Scratch::new("fl-many");
    let p = waits(&s);
    let fake = engine_with(&s, &[5], &stream(HEAD));
    for _ in 0..5 {
        p.looks_now();
    }
    assert_eq!(asked(&fake, "container.exec"), 1);
    assert!(p.is_at_work().is_some());
}

/// What was read in one run says nothing of another.
#[test]
fn a_port_of_a_later_run_finishes_nothing() {
    let s = Scratch::new("fl-run");
    let p = waits(&s);
    let _fake = engine_with(&s, &[5, 9], &stream(&format!("{HEAD}{OPEN}")));
    p.looks_now();
    assert!(p.is_at_work().is_some());
    assert!(!mark(&p).settled);
}

/// The engine is asked for a sample, with which it looks itself, and less often.
#[test]
fn an_image_without_cat_has_the_engine_look() {
    let s = Scratch::new("fl-blind");
    let p = waits(&s);
    let no: Value = fault(
        "invalid",
        "exec: \"cat\": executable file not found in $PATH",
    );
    let fake = engine_with(&s, &[5], &[always("container.exec", &no)]);
    p.looks_now();
    let ops = fake.ops();
    assert!(ops.iter().any(|o| o == "stats"), "{ops:?}");
    let looked = p.began.looked.lock().unwrap();
    assert!(looked.blind && !looked.is_due());
}

/// What needs it goes on as soon as the port is open, while the engine's list stays old.
#[tokio::test]
async fn what_needs_it_is_not_held_up_by_an_old_list() {
    let s = Scratch::new("fl-needs");
    let p = waits(&s);
    let _fake = engine_with(&s, &[5], &stream(&format!("{HEAD}{OPEN}")));
    let over = tokio::time::timeout(Duration::from_secs(4), p.is_no_more_at_work());
    assert!(over.await.is_ok());
}
