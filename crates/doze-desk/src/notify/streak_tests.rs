//! A failure streak is one note (the owner's report, 2026-12-11: a service that kept failing at start filled the
//! notices): said when it starts, said again in place once when doze stops trying, withdrawn when it recovers.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::StackKey;
use doze_control::{InstanceView, Timestamp};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn epoch() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_791_727_480)
}

fn ts(t: SystemTime) -> Value {
    serde_json::to_value(Timestamp::from_system_time(t)).unwrap()
}

fn market(v: Value) -> Vec<StackView> {
    let mut st = StackView::new(StackKey::new("market-1"));
    (st.name, st.dir, st.running) = ("market".into(), "~/code/market".into(), true);
    st.instances = Arc::new(serde_json::from_value::<Vec<InstanceView>>(json!([v])).unwrap());
    vec![st]
}

const HELD: &str =
    "127.0.0.1:8025 is held by post's mail\nmailpit not ready: exited during startup";

fn failed(n: u32, at: SystemTime) -> Value {
    json!({"name": "mailpit", "kind": "service", "state": "failed", "last_error": HELD,
        "restart_count": n, "restart_max": 5, "next_restart": ts(at + Duration::from_secs(1 << (n - 1)))})
}

fn braked() -> Value {
    json!({"name": "mailpit", "kind": "service", "state": "failed", "restart_count": 6, "restart_max": 5,
        "last_error": "127.0.0.1:8025 is held by post's mail; failed to start 6 times in a row; doze stopped trying; restart it once that is fixed\nmailpit not ready: exited during startup"})
}

fn up(n: u32, since: SystemTime) -> Value {
    json!({"name": "mailpit", "kind": "service", "state": "active", "restart_count": n, "started_at": ts(since)})
}

fn booting(n: u32) -> Value {
    json!({"name": "mailpit", "kind": "service", "state": "booting", "restart_count": n})
}

fn hidden(_: &str, _: &str) -> bool {
    false
}

#[test]
fn a_streak_is_one_note_said_again_once_when_doze_stops_trying() {
    let mut r = Rules::new();
    let at = epoch();
    assert!(
        r.next(&market(up(0, at - Duration::from_secs(600))), &hidden, at)
            .is_empty()
    );
    let mut said = Vec::new();
    // Five failed starts, each tried again by a connection after its backoff, some up for a moment in between (a
    // process that binds its first port, then dies on its second).
    for n in 1..=5u32 {
        let t = at + Duration::from_secs(u64::from(n) * 10);
        said.extend(r.next(&market(booting(n - 1)), &hidden, t));
        if n % 2 == 0 {
            said.extend(r.next(&market(up(n - 1, t)), &hidden, t));
        }
        said.extend(r.next(&market(failed(n, t)), &hidden, t));
        said.extend(r.next(&market(failed(n, t)), &hidden, t));
    }
    assert_eq!(said.len(), 1, "one note for the streak: {said:#?}");
    let first = &said[0];
    assert_eq!(first.id, "market-1/mailpit/crash");
    assert_eq!(first.title, "mailpit (market) failed to start");
    assert_eq!(first.body, "127.0.0.1:8025 is held by post's mail");
    assert_eq!(first.sub, "try 1 of 5 · next in 1s");
    // The sixth failure brakes it: said again, under the same id, so it replaces the first.
    let t = at + Duration::from_secs(70);
    let brake = r.next(&market(braked()), &hidden, t);
    assert_eq!(brake.len(), 1);
    assert_eq!(brake[0].id, first.id, "in place");
    assert_eq!(brake[0].title, "mailpit (market) keeps failing");
    assert_eq!(brake[0].body, "127.0.0.1:8025 is held by post's mail");
    assert_eq!(
        brake[0].sub,
        "6 in a row; doze stopped trying: restart it once that is fixed"
    );
    // Asked again, nothing more; nothing withdrawn while it is still braked.
    assert!(r.next(&market(braked()), &hidden, t).is_empty());
    assert!(r.ended().is_empty());
    // A person restarts it and it stays up: the streak is over and its note withdrawn once it has run for a minute.
    let back = t + Duration::from_secs(5);
    assert!(r.next(&market(up(6, back)), &hidden, back).is_empty());
    assert!(r.ended().is_empty(), "up for a moment is not over yet");
    let steady = back + doze_display::STEADY_AFTER;
    assert!(r.next(&market(up(6, back)), &hidden, steady).is_empty());
    assert_eq!(
        r.ended(),
        vec![
            "market-1/mailpit/crash".to_owned(),
            "market-1/mailpit/stuck".to_owned()
        ]
    );
}
