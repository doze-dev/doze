//! Go's attention tests (`view/attention_test.go`, `serve/attention_test.go`), each held as it was.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::away::{away_of, span};
use super::*;
use crate::conn::Conn;
use crate::page::time::Zone;
use crate::view::StackView;
use doze_control::{Event, InstanceView, Timestamp};
use doze_projects::StackKey;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Go's `t0`: 2026-11-06 14:00 UTC.
fn t0() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_793_973_600)
}

fn ts(t: SystemTime) -> Timestamp {
    Timestamp::from_system_time(t)
}

fn running(insts: serde_json::Value) -> StackView {
    let mut st = StackView::new(StackKey::new("/h/projects/shop-1"));
    (st.name, st.dir, st.running) = ("shop".into(), "/code/shop".into(), true);
    st.link.conn = Conn::Live;
    st.instances = Arc::new(serde_json::from_value::<Vec<InstanceView>>(insts).unwrap());
    st
}

fn ev(t: SystemTime, kind: &str, inst: &str) -> Event {
    serde_json::from_value(json!({"seq": 1, "time": ts(t), "kind": kind, "instance": inst}))
        .unwrap()
}

#[test]
fn a_crash_names_the_port_holder_and_its_print_ignores_the_try() {
    let mut st = running(
        json!([{"name": "api", "kind": "app", "state": "crashing", "last_error": "port 8080 is held by node (pid 4121) (exited with status 1)\nlisten tcp 127.0.0.1:8080: bind: address already in use", "restart_count": 3, "restart_max": 5, "held_by": {"address": "port 8080", "port": 8080, "pid": 4121, "command": "node"}}]),
    );
    let f = StackFacts::default();
    let items = stack_items(&st, &f, t0());
    assert_eq!(items.len(), 1);
    let it = &items[0];
    assert!(it.red && it.title == "api keeps crashing");
    assert_eq!(
        it.detail,
        "port 8080 is held by node (pid 4121) · try 3 of 5"
    );
    // The first is what ⏎ in the bell takes: it ends nobody's program.
    let fixes: Vec<_> = it
        .fixes
        .iter()
        .map(|f| (f.kind, f.pid, f.label.as_str()))
        .collect();
    assert_eq!(
        fixes,
        [
            (FixKind::Show, 0, "Show"),
            (FixKind::Holder, 4121, "Stop pid 4121 and start api")
        ]
    );
    let mut insts = (*st.instances).clone();
    insts[0].restart_count = 4;
    st.instances = Arc::new(insts);
    assert_eq!(stack_items(&st, &f, t0())[0].print, it.print);
}

/// Who holds the port is the daemon's answer (`held_by`), never the failure's words read back: a process doze did not
/// start is offered a stop; another stack's service, or this stack's own, is named and left alone.
#[test]
fn the_port_holder_is_the_daemons_answer() {
    let err = "listen tcp 127.0.0.1:8025: bind: address already in use";
    let cases = [
        (
            "a stranger",
            json!({"address": "127.0.0.1:8025", "port": 8025, "pid": 77, "command": "nginx"}),
            "port 8025 is held by nginx (pid 77) · try 3 of 5",
            "Show",
        ),
        (
            "another stack's service",
            json!({"address": "127.0.0.1:8025", "port": 8025, "stack": "market", "service": "mailpit"}),
            "port 8025 is held by market's mailpit · try 3 of 5",
            "Restart",
        ),
        (
            "this stack's own",
            json!({"address": "127.0.0.1:8025", "port": 8025, "own": true, "stack": "post", "service": "smtp"}),
            "port 8025 is held by post's smtp (this stack) · try 3 of 5",
            "Restart",
        ),
        (
            "no answer: the failure's own words",
            serde_json::Value::Null,
            "listen tcp 127.0.0.1:8025: bind: address already in use · try 3 of 5",
            "Restart",
        ),
    ];
    for (case, held_by, detail, first_fix) in cases {
        let st = running(
            json!([{"name": "mail", "kind": "app", "state": "crashing", "last_error": err, "restart_count": 3, "restart_max": 5, "held_by": held_by}]),
        );
        for _ in 0..2 {
            let items = stack_items(&st, &StackFacts::default(), t0());
            let it = &items[0];
            assert_eq!(it.detail, detail, "{case}");
            assert_eq!(it.fixes[0].label, first_fix, "{case}");
        }
    }
}

#[test]
fn a_failed_task_and_a_changed_file() {
    let st = running(json!([
        {"name": "migrate", "kind": "task", "task": {"result": "failed", "exit_code": 1, "ran_at": ts(t0())}, "last_error": "relation \"orders\" does not exist"},
        {"name": "db", "kind": "module", "state": "active"}
    ]));
    let ch = crate::overview::ConfigChanged {
        what: ".env".into(),
        text: ".env changed 4m ago".into(),
    };
    let items = stack_items(
        &st,
        &StackFacts {
            changed: Some(&ch),
            ..StackFacts::default()
        },
        t0(),
    );
    assert_eq!(items.len(), 2);
    assert_eq!(
        (
            items[0].kind,
            items[0].title.as_str(),
            items[0].fixes[0].verb
        ),
        ("task", "migrate failed", "task")
    );
    assert_eq!(
        (items[1].kind, items[1].red, items[1].fixes[0].verb),
        ("changed", false, "restart")
    );
    assert_eq!(items[1].title, ".env changed");
}

#[test]
fn a_missing_folder_says_only_that() {
    let mut st = StackView::new(StackKey::new("k"));
    (st.name, st.dir) = ("playground".into(), "/tmp/playground".into());
    let c = crate::overview::ConfigError {
        summary: "x".into(),
        ..Default::default()
    };
    let items = stack_items(
        &st,
        &StackFacts {
            missing: "the folder is gone",
            config: Some(&c),
            ..StackFacts::default()
        },
        t0(),
    );
    assert_eq!(items.len(), 1);
    assert_eq!(
        (items[0].title.as_str(), items[0].fixes[0].verb),
        ("playground's folder is gone", "remove")
    );
}

#[test]
fn a_daemon_down_and_a_failed_start() {
    let mut st = running(json!([]));
    (st.link.conn, st.link.last_frame) = (Conn::Down, Some(t0() - Duration::from_secs(120)));
    st.link.down_since = st.link.last_frame;
    let fail = StackFailure {
        what: "Restarting shop failed".into(),
        lines: vec!["exit 1".into()],
        ..Default::default()
    };
    let items = stack_items(
        &st,
        &StackFacts {
            failed: Some(&fail),
            ..StackFacts::default()
        },
        t0(),
    );
    assert_eq!(
        (items.len(), items[0].kind, items[1].kind, items[1].red),
        (2, "failed", "daemon", true)
    );
    let refused = StackFailure {
        kept: true,
        ..fail.clone()
    };
    let facts = StackFacts {
        failed: Some(&refused),
        ..StackFacts::default()
    };
    assert_eq!(
        stack_items(&st, &facts, t0())[0].detail,
        "nothing was stopped · exit 1"
    );
    // A running stack's failure cannot be tried again from here: only dismissed.
    assert_eq!(
        (items[0].fixes.len(), items[0].fixes[0].kind),
        (1, FixKind::Dismiss)
    );
    assert!(items[0].mono && items[0].detail == "exit 1");
}

/// The stack's daemon dropped `ago` before t0.
fn dropped(ago: Duration) -> StackView {
    let mut st = running(json!([{"name": "api", "kind": "app", "state": "running"}]));
    st.link.conn = Conn::Down;
    st.link.last_frame = Some(t0() - ago);
    st.link.down_since = Some(t0() - ago);
    st
}

fn daemon_items(st: &StackView, now: SystemTime) -> usize {
    stack_items(st, &StackFacts::default(), now)
        .iter()
        .filter(|i| i.kind == "daemon")
        .count()
}

#[test]
fn a_drop_says_nothing_until_it_lasts() {
    // On every down the socket closes as the daemon exits, before the stack is seen stopped; on every up the first
    // dial can come before the daemon listens. Neither is a daemon that stopped answering.
    assert_eq!(daemon_items(&dropped(Duration::ZERO), t0()), 0);
    assert_eq!(
        daemon_items(&dropped(Duration::from_millis(1_900)), t0()),
        0
    );
    // Sustained: said, so a crashed or hung daemon is flagged as soon as the window is over.
    assert_eq!(daemon_items(&dropped(crate::LOST_AFTER), t0()), 1);
    assert_eq!(daemon_items(&dropped(Duration::from_secs(60)), t0()), 1);
}

#[test]
fn a_drop_during_this_apps_action_says_nothing() {
    let mut st = dropped(Duration::from_secs(60));
    st.acting = true;
    assert_eq!(daemon_items(&st, t0()), 0, "the action's own doing");
    // The action ends with the daemon still not answering: a loss counts from then.
    st.acting = false;
    st.link.settle(t0());
    assert_eq!(daemon_items(&st, t0() + Duration::from_secs(1)), 0);
    assert_eq!(daemon_items(&st, t0() + crate::LOST_AFTER), 1);
}

#[test]
fn a_new_start_is_connecting_not_the_last_sessions_down() {
    // A stack just found running starts at Connecting: nothing to say however long ago its last frame was.
    let mut st = running(json!([]));
    st.link = crate::Link::default();
    assert_eq!(st.conn_shown(t0()), Conn::Connecting);
    assert_eq!(daemon_items(&st, t0() + Duration::from_secs(60)), 0);
}

#[test]
fn attention_sorts_counts_and_hides() {
    let it = |id: &str, print: &str, red, fixed| Item {
        id: id.into(),
        print: print.into(),
        red,
        fixed,
        ..Item::default()
    };
    let items = vec![
        it("y1", "a", false, false),
        it("r1", "b", true, false),
        it("r2", "c", true, false),
        it("g", "d", true, true),
    ];
    let nn = [
        ("r2".to_owned(), "c".to_owned()),
        ("y1".to_owned(), "old".to_owned()),
    ]
    .into_iter()
    .collect();
    let a = attention_of(items, &nn);
    assert_eq!((a.red, a.yellow, a.hidden), (1, 1, 1));
    let order: Vec<&str> = a.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(order, ["r1", "y1", "g"]);
}

#[test]
fn away_says_what_happened_while_the_window_was_closed() {
    let closed = t0() - Duration::from_secs(3 * 3600 + 12 * 60);
    let mut st = running(json!([
        {"name": "api", "kind": "app", "state": "active"},
        {"name": "migrate", "kind": "task", "task": {"result": "failed", "exit_code": 1, "ran_at": ts(t0() - Duration::from_secs(20 * 60))}}
    ]));
    st.events = Arc::new(
        vec![
            ev(closed - Duration::from_secs(60), "crash", "api"), // before: not news
            ev(t0() - Duration::from_secs(90 * 60), "crash", "api"),
            ev(t0() - Duration::from_secs(80 * 60), "crash", "api"),
            ev(t0() - Duration::from_secs(70 * 60), "wake", "api"),
        ]
        .into(),
    );
    let a = away_of(std::slice::from_ref(&st), closed, t0(), Zone::UTC).unwrap();
    assert_eq!((a.r#for.as_str(), a.events.len()), ("3 h 12 m", 2));
    assert_eq!(
        (a.events[0].instance.as_str(), a.events[0].tone),
        ("migrate", "bad")
    );
    assert_eq!(a.events[1].what, "crashed twice in shop and started again");
    assert_eq!(a.events[1].at, "12:30, 12:40");
    assert!(away_of(&[running(json!([]))], closed, t0(), Zone::UTC).is_none());
    assert_eq!(
        (
            span(Duration::from_secs(40 * 60)),
            span(Duration::from_secs(7200)),
            span(Duration::from_secs(3 * 86_400))
        ),
        ("40 m".into(), "2 h".into(), "3 days".into())
    );
}

#[test]
fn a_silent_wake_is_stuck_and_a_busy_one_is_not() {
    let mut st = running(json!([{"name": "kafka", "kind": "module", "state": "booting"}]));
    st.events = Arc::new(
        vec![
            ev(t0() - Duration::from_secs(360), "wake", "kafka"),
            ev(t0() - Duration::from_secs(180), "step", "kafka"),
        ]
        .into(),
    );
    let items = stack_items(&st, &StackFacts::default(), t0());
    assert_eq!(
        (items.len(), items[0].title.as_str(), items[0].red),
        (1, "kafka is still waking", true)
    );
    // Nor is one that waits for an image that is on its way, its own or that of what it needs.
    let events = st.events.clone();
    let db = json!({"name": "db", "kind": "container", "state": "booting", "pulling": {"said": "pulling redis:8 · 2 of 6 layers"}});
    st = running(
        json!([{"name": "kafka", "kind": "module", "state": "booting", "needs": ["db"]}, db]),
    );
    st.events = events;
    assert!(stack_items(&st, &StackFacts::default(), t0()).is_empty());
    let mut e = (*st.events).clone();
    st = running(json!([{"name": "kafka", "kind": "module", "state": "booting"}]));
    e.push(ev(t0() - Duration::from_secs(10), "step", "kafka"));
    st.events = Arc::new(e);
    assert!(stack_items(&st, &StackFacts::default(), t0()).is_empty());
}

#[test]
fn a_stack_that_ended_unasked_is_red() {
    let mut st = StackView::new(StackKey::new("k"));
    (st.name, st.dir) = ("shop".into(), "/code/shop".into());
    (st.last_up, st.last_down) = (
        Some(t0() - Duration::from_secs(13 * 60)),
        Some(t0() - Duration::from_secs(36_000)),
    );
    let items = stack_items(&st, &StackFacts::default(), t0());
    assert_eq!(
        (items.len(), items[0].title.as_str(), items[0].fixes[0].verb),
        (1, "shop stopped without being asked", "up-last")
    );
    st.last_down = Some(t0() - Duration::from_secs(60)); // doze down ran after it was up
    assert!(stack_items(&st, &StackFacts::default(), t0()).is_empty());
    (st.last_down, st.last_up) = (None, Some(t0() - Duration::from_secs(10))); // a start in its first moment
    assert!(stack_items(&st, &StackFacts::default(), t0()).is_empty());
}

#[test]
fn a_restart_of_the_computer_is_no_crash_and_what_did_not_come_back_says_why() {
    let mut st = StackView::new(StackKey::new("k"));
    (st.name, st.dir) = ("shop".into(), "/code/shop".into());
    st.last_up = Some(t0() - Duration::from_secs(13 * 60));
    st.ended_by_restart = true;
    assert!(stack_items(&st, &StackFacts::default(), t0()).is_empty());
    st.not_back = "doze.hcl was edited since it ran".into();
    // The app's stop at the shutdown came after it was up.
    st.last_down = Some(t0() - Duration::from_secs(60));
    let items = stack_items(&st, &StackFacts::default(), t0());
    let said: Vec<_> = items
        .iter()
        .map(|i| (i.title.as_str(), i.detail.as_str(), i.red))
        .collect();
    let title = "shop did not come back after the restart";
    assert_eq!(said, [(title, "doze.hcl was edited since it ran", false)]);
    // Once its folder is known to be gone, that alone is said, with no moment of both.
    let gone = StackFacts {
        missing: "the folder is gone",
        ..StackFacts::default()
    };
    let (mut s, none) = (Steady::default(), std::collections::BTreeMap::new());
    let mut step = |f: &StackFacts<'_>| {
        let items = stack_items(&st, f, t0());
        s.step(items, std::slice::from_ref(&st), &|_| false, &none, t0())
    };
    assert_eq!(step(&StackFacts::default()).items.len(), 1);
    let all = step(&gone).items;
    let titles: Vec<_> = all.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(titles, ["shop's folder is gone"]);
    st.running = true;
    assert!(stack_items(&st, &StackFacts::default(), t0()).is_empty());
}

/// Builds the list as the app does at `now`.
fn build(
    s: &mut Steady,
    st: &StackView,
    nn: &std::collections::BTreeMap<String, String>,
    now: SystemTime,
) -> Attention {
    let items = stack_items(st, &StackFacts::default(), now);
    s.step(items, std::slice::from_ref(st), &|_| false, nn, now)
}

#[test]
fn a_crash_that_stops_is_fixed_only_after_its_grace_then_leaves() {
    for aside in [false, true] {
        let mut st = running(
            json!([{"name": "api", "kind": "app", "state": "crashing", "last_error": "boom"}]),
        );
        let (mut s, mut nn, mut now) = (Steady::default(), std::collections::BTreeMap::new(), t0());
        let a = build(&mut s, &st, &nn, now);
        let it = a.items[0].clone();
        assert!(it.red && it.id.ends_with("/api"));
        if aside {
            not_now(&mut nn, &it.id, Some(&it.print));
        }
        st.instances = Arc::new(
            serde_json::from_value(json!([{"name": "api", "kind": "app", "state": "active"}]))
                .unwrap(),
        );
        now += Duration::from_secs(1);
        let a = build(&mut s, &st, &nn, now);
        if !aside {
            assert!(
                a.items.first().is_some_and(|i| !i.fixed),
                "within its grace it stays as it was"
            );
        }
        now += GRACE_FOR + Duration::from_secs(1);
        let a = build(&mut s, &st, &nn, now);
        match a.items.first() {
            Some(i) if aside => panic!("put aside, yet shown: {i:?}"),
            None if !aside => panic!("after its grace it should say fixed"),
            Some(i) => assert!(i.fixed && i.fixes.is_empty() && a.red == 0),
            None => {}
        }
        now += FIXED_FOR + Duration::from_secs(1);
        assert!(
            build(&mut s, &st, &nn, now).items.is_empty(),
            "a fixed item leaves"
        );
        assert!(!s.waiting());
    }
}

#[test]
fn a_failed_task_outlives_its_stack() {
    let mut st = running(
        json!([{"name": "migrate", "kind": "task", "task": {"result": "failed", "exit_code": 1, "ran_at": ts(t0())}}]),
    );
    let (mut s, nn, mut now) = (Steady::default(), std::collections::BTreeMap::new(), t0());
    let task = build(&mut s, &st, &nn, now).items[0].clone();
    assert_eq!(task.kind, "task");
    st.running = false;
    st.instances = Arc::default();
    now += GRACE_FOR + Duration::from_secs(1);
    let a = build(&mut s, &st, &nn, now);
    let it = a.items.iter().find(|i| i.id == task.id).unwrap();
    assert!(!it.fixed && it.red && it.fixes[0].verb == "up-last" && it.fixes[0].label == "Up shop");
    assert!(it.detail.ends_with(" · its stack is stopped"));
    // A stack mid-action carries its items as they were.
    let a = s.step(
        Vec::new(),
        std::slice::from_ref(&st),
        &|_| true,
        &nn,
        now + Duration::from_secs(60),
    );
    assert_eq!(a.items.len(), 1);
}

#[test]
fn dismissed_items_leave_quietly() {
    let st = running(json!([{"name": "api", "kind": "app", "state": "crashing"}]));
    let (mut s, nn) = (Steady::default(), std::collections::BTreeMap::new());
    build(&mut s, &st, &nn, t0());
    s.quiet(|i| i.instance == "api");
    let healthy = running(json!([{"name": "api", "kind": "app", "state": "active"}]));
    let a = build(&mut s, &healthy, &nn, t0() + Duration::from_secs(1));
    assert!(a.items.is_empty());
}

#[test]
fn the_bell_says_what_go_says() {
    let a = |red, yellow| Attention {
        red,
        yellow,
        ..Attention::default()
    };
    assert_eq!(
        a(2, 1).bell_label(),
        "Needs you: 2 broken now, 1 worth doing"
    );
    assert_eq!(a(2, 0).bell_label(), "Needs you: 2 broken now");
    assert_eq!(a(0, 3).bell_label(), "Needs you: 3 worth doing");
    assert_eq!(a(0, 0).bell_label(), "Needs you: nothing");
}

#[test]
fn away_says_what_an_instance_said_was_wrong_and_whether_it_still_is() {
    let closed = t0() - Duration::from_secs(3600);
    let st = {
        let mut st = running(json!([
            {"name": "events", "kind": "module", "state": "active",
             "checks": [{"id": "offline", "name": "2 partitions are offline", "status": "bad"}]},
            {"name": "cloud", "kind": "module", "state": "active"}
        ]));
        let said = |t, inst: &str, detail: &str| -> Event {
            serde_json::from_value(json!({"seq": 1, "time": ts(t), "kind": "health", "instance": inst, "detail": detail}))
                .unwrap()
        };
        st.events = Arc::new(
            vec![
                said(
                    t0() - Duration::from_secs(50 * 60),
                    "events",
                    "bad: 2 partitions are offline",
                ),
                said(
                    t0() - Duration::from_secs(40 * 60),
                    "cloud",
                    "warn: data passed 20 GB",
                ),
                said(
                    t0() - Duration::from_secs(30 * 60),
                    "cloud",
                    "cleared: data passed 20 GB",
                ),
            ]
            .into(),
        );
        st
    };
    let a = away_of(std::slice::from_ref(&st), closed, t0(), Zone::UTC).unwrap();
    let lines: Vec<(&str, &str, &str, &str)> = a
        .events
        .iter()
        .map(|e| (e.instance.as_str(), e.what.as_str(), e.now.as_str(), e.tone))
        .collect();
    assert_eq!(
        lines,
        [
            (
                "cloud",
                "said data passed 20 GB in shop",
                "no longer",
                "dim"
            ),
            (
                "events",
                "said 2 partitions are offline in shop",
                "still so · in Needs you",
                "bad"
            ),
        ]
    );
}

#[test]
fn a_running_instances_condition_is_in_needs_you_beside_nothing_else() {
    let st = running(json!([
        {"name": "events", "kind": "module", "state": "active",
         "checks": [{"id": "offline", "name": "2 partitions are offline", "status": "bad", "restart": true},
                    {"id": "large", "name": "data passed 20 GB", "status": "warn"}]}
    ]));
    let items = stack_items(&st, &StackFacts::default(), t0());
    let a = attention_of(items, &BTreeMap::new());
    assert_eq!((a.red, a.yellow), (1, 1));
    assert_eq!(a.items[0].title, "events: 2 partitions are offline");
    assert_eq!(a.items[0].fixes[0].verb, "restart");
}

/// Data that is not used any more is a yellow item that shows the stack's page, and leaves without "fixed".
#[test]
fn unused_data_is_said_and_leaves_quietly() {
    let st = running(json!([]));
    let said = ["container \"db\" starts without what is in volume \"data\"".to_owned()];
    let facts = StackFacts {
        without: &said,
        ..StackFacts::default()
    };
    let items = stack_items(&st, &facts, t0());
    let one: Vec<&Item> = items.iter().filter(|i| i.kind == "without").collect();
    assert_eq!(one.len(), 1);
    assert!(!one[0].red && one[0].detail == said[0] && one[0].show.is_some());
    let mut steady = Steady::default();
    let none = BTreeMap::new();
    let of = |a: &Attention| a.items.iter().filter(|i| i.kind == "without").count();
    let stacks = [st];
    let a = steady.step(items, &stacks, &|_| false, &none, t0());
    assert_eq!(of(&a), 1);
    let a = steady.step(Vec::new(), &stacks, &|_| false, &none, t0());
    assert_eq!(of(&a), 0);
}

/// "Not now" is for the one time: a daemon or a folder that stops answering again is told again.
#[test]
fn what_hangs_again_is_told_again() {
    let hides = |st: &StackView, not_now: &BTreeMap<String, String>| {
        let items = stack_items(st, &StackFacts::default(), t0());
        assert_eq!(items.len(), 1);
        attention_of(items, not_now).hidden == 1
    };
    let put_aside = |st: &StackView| -> BTreeMap<String, String> {
        let items = stack_items(st, &StackFacts::default(), t0());
        items.into_iter().map(|i| (i.id, i.print)).collect()
    };
    let mut st = dropped(Duration::from_secs(60));
    let not_now = put_aside(&st);
    assert!(hides(&st, &not_now));
    st.link.down_since = Some(t0() - Duration::from_secs(20));
    assert!(!hides(&st, &not_now), "it answered in between");

    let mut st = running(json!([]));
    let mut silent = |secs| {
        Arc::make_mut(&mut st.folder).silent = Some(t0() - Duration::from_secs(secs));
        st.clone()
    };
    let not_now = put_aside(&silent(60));
    assert!(hides(&silent(60), &not_now));
    assert!(!hides(&silent(20), &not_now));
}

/// To end it is spoken of once it is offered.
#[test]
fn a_daemon_that_is_silent_is_ended_only_after_a_while() {
    let said = |secs| {
        let items = stack_items(
            &dropped(Duration::from_secs(secs)),
            &StackFacts::default(),
            t0(),
        );
        let offered = items[0]
            .fixes
            .iter()
            .any(|f| f.label.starts_with("Stop it now"));
        (items[0].detail.contains("stop it now"), offered)
    };
    assert_eq!(said(5), (false, false));
    assert_eq!(said(11), (true, true));
}
