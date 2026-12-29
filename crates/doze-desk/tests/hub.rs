//! The Go hub's tests (`internal/desk/hub/hub_test.go`), against fixture daemons on real sockets.
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

#[cfg(unix)]
use common::script;
use common::{Home, daemon, daemon_at, until, wait};
use doze_control::fixture::{Script, Step, temp_socket};
use doze_control::{Event, Frame, InstanceView, Op, Response, Verb};
#[cfg(unix)]
use doze_desk::StackView;
use doze_desk::{Conn, Error, Hub, Parts, name_from_key};
use std::path::Path;
use std::time::Duration;

fn inst(name: &str, kind: &str, state: &str) -> InstanceView {
    InstanceView {
        name: name.into(),
        kind: kind.into(),
        state: state.into(),
        ..InstanceView::default()
    }
}

fn shop_status() -> Response {
    Response {
        ok: true,
        stack: "shop".into(),
        dir: "/code/shop".into(),
        instances: vec![inst("db", "module", "active"), inst("api", "app", "reaped")],
        ..Response::default()
    }
}

#[test]
fn running_stacks_are_found_and_followed() {
    let script = Script {
        status: shop_status(),
        hold: true,
        steps: vec![
            Step::Frame(Box::new(Frame {
                topic: "instances".into(),
                instances: vec![inst("api", "app", "booting")],
                ..Frame::default()
            })),
            Step::Frame(Box::new(Frame {
                topic: "journal".into(),
                event: Some(Event {
                    seq: 7,
                    kind: "wake".into(),
                    instance: "api".into(),
                    ..Event::default()
                }),
                ..Frame::default()
            })),
        ],
        ..Script::default()
    };
    let Some(d) = daemon("found", script) else {
        return;
    };
    let home = Home::new();
    let key = home.stack("shop-1", &d);
    let hub = Hub::start(home.options());
    let s = until(&hub, &key, "live with the event", |s| {
        s.link.conn == Conn::Live && s.events.len() == 1 && s.name == "shop"
    });
    assert_eq!((s.dir.as_str(), s.running), ("/code/shop", true));
    let names: Vec<_> = s
        .instances
        .iter()
        .map(|v| (v.name.as_str(), v.state.as_str()))
        .collect();
    assert_eq!(
        names,
        [("api", "booting"), ("db", "active")],
        "instances after the frame"
    );
    assert_eq!(s.events.first().map(|e| e.seq), Some(7));

    hub.verb(&key, Verb::Wake, "api").unwrap();
    let wakes: Vec<_> = d
        .requests()
        .into_iter()
        .filter(|r| r.known_op() == Some(Op::Wake))
        .collect();
    assert_eq!(wakes.len(), 1);
    assert_eq!(wakes.first().map(|r| r.db.as_str()), Some("api"));
}

#[test]
fn a_daemon_that_stops_answering_is_down_then_retried() {
    let sock = temp_socket("down");
    let script = Script {
        status: shop_status(),
        hold: true,
        ..Script::default()
    };
    let Some(d) = daemon_at(&sock, script.clone()) else {
        return;
    };
    let home = Home::new();
    let key = home.stack("shop-1", &d);
    let hub = Hub::start(home.options());
    until(&hub, &key, "live", |s| s.link.conn == Conn::Live);

    d.stop();
    let s = until(&hub, &key, "down", |s| s.link.conn == Conn::Down);
    assert!(
        s.link.retry_at.is_some(),
        "a down stack says when it retries"
    );
    assert!(!s.link.error.is_empty(), "and why");
    assert!(matches!(
        hub.verb(&key, Verb::Sleep, "db"),
        Err(Error::NotResponding)
    ));

    // The daemon comes back; the hub's retry finds it without being told.
    let _back = daemon_at(&sock, script).unwrap();
    let s = until(&hub, &key, "live again", |s| s.link.conn == Conn::Live);
    assert!(s.link.retry_at.is_none() && s.link.error.is_empty());
}

#[test]
fn stopped_stacks_come_from_the_project_record() {
    let home = Home::new();
    let key = home.record(
        "old-1",
        r#"{"schema":1,"config":"/code/old/doze.hcl","name":"old","last_down":"1970-01-01T00:01:40Z","last_set":["api"]}"#,
    );
    let hub = Hub::new(home.options());
    hub.refresh();
    let st = hub.stacks();
    assert_eq!(st.len(), 1);
    let s = st.first().unwrap();
    assert!(!s.running);
    assert_eq!((s.name.as_str(), s.dir.as_str()), ("old", "/code/old"));
    assert_eq!(s.last_set, ["api"]);
    assert_eq!(
        s.last_down,
        Some(std::time::UNIX_EPOCH + Duration::from_secs(100))
    );

    // The first refresh is reported, once.
    let b = hub.updates().recv_blocking().unwrap();
    assert!(b.hub.contains(Parts::LIST), "{b:?}");
    hub.refresh();
    std::thread::sleep(Duration::from_millis(60));
    assert!(
        hub.updates().try_recv().is_err(),
        "an unchanged refresh is not reported"
    );

    assert!(matches!(
        hub.verb(&key, Verb::Wake, ""),
        Err(Error::NotRunning)
    ));
}

#[test]
fn a_stack_whose_socket_vanishes_is_dropped() {
    let Some(d) = daemon(
        "vanish",
        Script {
            status: shop_status(),
            hold: true,
            ..Script::default()
        },
    ) else {
        return;
    };
    let home = Home::new();
    let key = home.stack("shop-1", &d);
    let hub = Hub::start(home.options());
    wait("the stack is found", || hub.stacks().len() == 1);
    home.remove_socket(&key);
    wait("the stack is dropped", || hub.stacks().is_empty());
    // Its thread is gone with it: the daemon's stream is cancelled.
    wait("the stream ends", || d.streams() == 0);
}

#[test]
fn a_stack_seen_running_and_recorded_keeps_its_record() {
    let Some(d) = daemon(
        "record",
        Script {
            status: shop_status(),
            hold: true,
            ..Script::default()
        },
    ) else {
        return;
    };
    let home = Home::new();
    let key = home.stack("shop-1", &d);
    home.record(
        "shop-1",
        r#"{"schema":1,"config":"/code/shop/doze.hcl","name":"shop","last_set":["api","worker"]}"#,
    );
    let hub = Hub::start(home.options());
    let s = until(&hub, &key, "the record is read", |s| !s.last_set.is_empty());
    assert!(s.running, "a running stack is not also listed as stopped");
    assert_eq!(s.last_set, ["api", "worker"]);
    assert_eq!(hub.stacks().len(), 1);
}

#[test]
fn a_daemon_that_says_no_name_is_named_by_its_folder() {
    let Some(d) = daemon(
        "noname",
        Script {
            hold: true,
            ..Script::default()
        },
    ) else {
        return;
    };
    let home = Home::new();
    let key = home.stack("ai-interview-bed9cc55", &d);
    let hub = Hub::start(home.options());
    let s = until(&hub, &key, "live", |s| s.link.is_live());
    assert_eq!(s.name, "ai-interview");
}

#[test]
fn names_from_keys() {
    for (k, want) in [
        ("ai-interview-bed9cc55", "ai-interview"),
        ("/h/.doze/projects/shop-918fa699", "shop"),
        ("shop-918fa699", "shop"),
        ("odd", "odd"),
        ("x-notahash", "x-notahash"),
        ("-918fa699", "-918fa699"),
        ("shop-918FA699", "shop-918FA699"),
    ] {
        assert_eq!(name_from_key(Path::new(k)), want, "{k}");
    }
}

#[test]
fn verbs_and_actions_go_on_a_connection_of_their_own() {
    let script = Script {
        status: shop_status(),
        hold: true,
        admin_result: "purged 3 messages".into(),
        ..Script::default()
    };
    let Some(d) = daemon("actions", script) else {
        return;
    };
    let home = Home::new();
    let key = home.stack("shop-1", &d);
    let hub = Hub::start(home.options());
    until(&hub, &key, "live", |s| {
        s.link.conn == Conn::Live && s.name == "shop"
    });
    let before = d.accepted();
    assert_eq!(
        hub.admin(&key, "events", "purge", "orders", "").unwrap(),
        "purged 3 messages"
    );
    hub.verb(&key, Verb::Sleep, "db").unwrap();
    assert_eq!(d.accepted(), before + 2, "one short-lived connection each");
    assert_eq!(d.streams(), 1, "the stream was not touched");
}

/// A container's reset: what would go is asked of the daemon first, and what went is said after; a refusal, and a
/// daemon from before `resetplan` (whose reset leaves the volumes), are said and never asked about.
#[test]
fn a_containers_reset_is_planned_then_said() {
    let view = |refused: &str| {
        serde_json::json!({"ok": true, "reset": {"empty": true, "refused": refused,
            "deletes": [{"what": "volume", "name": "shop-db-data"}]}})
    };
    let answer = |op: &str, on: &str, response: serde_json::Value| {
        serde_json::from_value(serde_json::json!({"op": op, "instance": on, "response": response}))
            .unwrap()
    };
    let script = Script {
        status: shop_status(),
        hold: true,
        answers: vec![
            answer("resetplan", "db", view("")),
            answer("reset", "db", view("")),
            answer("resetplan", "held", view("another container has it")),
        ],
        ..Script::default()
    };
    let Some(d) = daemon("reset", script) else {
        return;
    };
    let home = Home::new();
    let key = home.stack("shop-1", &d);
    let hub = Hub::start(home.options());
    until(&hub, &key, "live", |s| s.link.conn == Conn::Live);
    let plan = hub.reset_plan(&key, "db").unwrap();
    assert_eq!(plan.deletes_said(None), "volume shop-db-data");
    // What the dialog lists is what its button agrees to, and the daemon is told it.
    let asked = doze_desk::act::reset_container_dialog("db", &plan, None);
    assert_eq!(asked.agreed, Some(vec!["shop-db-data".to_owned()]));
    assert_eq!(
        hub.reset(&key, "db", asked.agreed.clone())
            .unwrap()
            .unwrap(),
        "db reset — deleted volume shop-db-data; the next wake starts it empty"
    );
    let sent = d.requests().into_iter().find(|r| r.op == "reset").unwrap();
    assert_eq!(sent.agreed, asked.agreed);
    let said = |name: &str| hub.reset_plan(&key, name).unwrap_err().to_string();
    assert_eq!(
        said("held"),
        "held cannot be reset now: another container has it"
    );
    assert!(
        said("old").contains("from an older doze"),
        "{}",
        said("old")
    );
}

/// A daemon that was killed and is back between two looks: its follower reaches the new one by itself, and the look that
/// finds the other pid keeps what it says.
#[cfg(unix)]
#[test]
fn a_new_daemon_the_follower_found_is_not_followed_afresh() {
    let home = Home::new();
    let Some(d) = daemon("hub-back", script("market")) else {
        return;
    };
    let key = home.stack("market-1", &d);
    let pid = |p: u32| std::fs::write(key.run_dir().join("doze.pid"), p.to_string()).unwrap();
    pid(std::process::id());
    let mut o = home.options();
    // Only the looks this test asks for.
    o.every = Duration::from_secs(3600);
    let hub = Hub::start(o);
    hub.refresh();
    let told = |s: &StackView| s.link.is_live() && !s.instances.is_empty();
    until(&hub, &key, "it is live", told);
    let before = d.accepted();
    d.hang_up();
    // The second is the question a follower asks once it is live: by then the loss was heard.
    wait("its follower is back", || d.accepted() >= before + 2);
    until(&hub, &key, "it is live again", told);
    pid(std::os::unix::process::parent_id());
    hub.refresh();
    let s = hub.stack(&key).unwrap();
    assert!(
        told(&s),
        "{:?} with {} services",
        s.link.conn,
        s.instances.len()
    );
}

/// A stop left something running; somebody then started the stack elsewhere, and stopped it: what that first stop left is
/// no matter any more.
#[test]
fn a_stack_that_ran_again_is_not_said_to_be_not_all_stopped() {
    let script = Script {
        status: shop_status(),
        hold: true,
        ..Script::default()
    };
    let Some(d) = daemon("again", script) else {
        return;
    };
    let home = Home::new();
    let key = home.record(
        "shop-1",
        r#"{"schema":1,"config":"/code/shop/doze.hcl","name":"shop"}"#,
    );
    let hub = Hub::new(home.options());
    let left = || hub.stack(&key).unwrap().still_runs.is_some();
    hub.refresh();
    hub.set_still_runs(&key, doze_desk::still_runs::StillRuns::default());
    hub.refresh();
    assert!(left(), "nobody started it");
    home.stack("shop-1", &d);
    hub.refresh();
    assert!(hub.stack(&key).unwrap().running);
    home.remove_socket(&key);
    hub.refresh();
    assert!(!left());
}
