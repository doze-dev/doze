//! Needs you over a failure streak: one item, updated in place with the count, its print (what putting it aside
//! remembers) the same for the whole streak, and its fixes Restart and Logs.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::conn::Conn;
use crate::view::StackView;
use doze_control::InstanceView;
use doze_projects::StackKey;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

fn market(v: serde_json::Value) -> StackView {
    let mut st = StackView::new(StackKey::new("/h/projects/market-1"));
    (st.name, st.dir, st.running) = ("market".into(), "/code/market".into(), true);
    st.link.conn = Conn::Live;
    st.instances = Arc::new(serde_json::from_value::<Vec<InstanceView>>(json!([v])).unwrap());
    st
}

const HELD: &str = "127.0.0.1:8025 is held by post's mail";

#[test]
fn a_streak_is_one_item_whose_count_moves_and_whose_print_does_not() {
    let now = UNIX_EPOCH + Duration::from_secs(1_793_973_600);
    let f = StackFacts::default();
    let item = |v| {
        let items = stack_items(&market(v), &f, now);
        assert_eq!(items.len(), 1);
        items[0].clone()
    };
    let one = item(
        json!({"name": "mailpit", "kind": "service", "state": "failed", "restart_count": 1,
        "restart_max": 5, "last_error": format!("{HELD}\nmailpit not ready: exited during startup")}),
    );
    assert_eq!(one.title, "mailpit failed to start");
    assert_eq!(one.detail, format!("{HELD} · try 1 of 5"));
    let three = item(
        json!({"name": "mailpit", "kind": "service", "state": "failed", "restart_count": 3,
        "restart_max": 5, "last_error": format!("{HELD}\nmailpit not ready: exited during startup"),
        "next_restart": doze_control::Timestamp::from_system_time(now + Duration::from_secs(4))}),
    );
    assert_eq!(three.title, "mailpit keeps failing to start");
    assert_eq!(three.detail, format!("{HELD} · try 3 of 5, next in 4s"));
    let braked = item(
        json!({"name": "mailpit", "kind": "service", "state": "failed", "restart_count": 6,
        "restart_max": 5, "last_error": format!("{HELD}; failed to start 6 times in a row; doze stopped trying; restart it once that is fixed")}),
    );
    assert_eq!(braked.title, "mailpit keeps failing");
    assert_eq!(
        braked.detail,
        format!("{HELD} · 6 in a row; doze stopped trying: restart it once that is fixed")
    );
    for it in [&one, &three, &braked] {
        assert_eq!(
            it.id, "instance:/h/projects/market-1/mailpit",
            "one item, in place"
        );
        assert_eq!(
            it.print,
            format!("failed|{HELD}"),
            "put aside once, it stays aside for the streak"
        );
        let labels: Vec<_> = it.fixes.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, ["Restart", "Logs"]);
    }
}
