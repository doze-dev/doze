//! What the stack takes from the engine's answer to `container.ready`, against the scripted engine.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::*;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};

const NAME: &str = "shop-pg";

fn view(phase: &str, extra: &Value) -> Value {
    let mut c = json!({"id": "5ea7", "name": NAME, "image": "postgres:17",
        "image_digest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": phase,
        "created_ms": 1, "request": {}, "sleep": {"rule": "never"}});
    for (k, v) in extra.as_object().unwrap() {
        c[k] = v.clone();
    }
    json!({"ok": {"container": c}})
}

fn ready(state: &str, probe: &str, why: Option<&str>) -> Value {
    view(
        "running",
        &json!({"ready": {"state": state, "probe": probe, "within_ms": 60000, "why": why}}),
    )
}

fn refused(code: &str, message: &str) -> Value {
    json!({"err": {"code": code, "message": message}})
}

struct Asked {
    got: Result<Readied, NotReady>,
    ops: Vec<String>,
    /// What was sent, as it was sent.
    sent: Vec<String>,
}

/// One wait against an engine that answers `lines` in turn.
fn asked(tag: &str, exec: bool, over: bool, lines: &[(&str, Value)]) -> Asked {
    asked_for(tag, (exec, over, Duration::from_secs(20)), lines)
}

/// [`asked`], for at most `patience`.
fn asked_for(
    tag: &str,
    (exec, over, patience): (bool, bool, Duration),
    lines: &[(&str, Value)],
) -> Asked {
    let dir = std::env::temp_dir().join(format!("dzr-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut script = vec![r#"{"hello": {"proto": 1, "version": "0.1.0"}}"#.to_owned()];
    script.extend(
        lines
            .iter()
            .map(|(on, frame)| json!({"on": on, "frames": [frame]}).to_string()),
    );
    let fake = FakeEngine::start(&dir, &script.join("\n")).unwrap();
    let wait = Wait {
        socket: fake.socket().to_owned(),
        name: NAME.into(),
        exec,
        judged: ReadyAsk {
            probe: Some("log:up".into()),
            within_ms: None,
        },
        since_ms: 1000,
        until: Instant::now() + patience,
        over: Arc::new(AtomicBool::new(over)),
    };
    let out = Asked {
        got: wait.run(),
        ops: fake.ops(),
        sent: fake.seen(),
    };
    drop(fake);
    let _ = std::fs::remove_dir_all(&dir);
    out
}

#[test]
fn the_engines_answer_is_the_stacks() {
    let why = "not ready within 60 s: port 5432 does not listen";
    let rows = [
        (ready("ready", "port 5432", None), Ok(Readied::Checked)),
        (ready("ready", "running", None), Ok(Readied::Running)),
        (
            ready("not-ready", "port 5432", Some(why)),
            Err(NotReady::Late(why.into())),
        ),
        // One that runs and says nothing of it.
        (view("running", &json!({})), Ok(Readied::Unsaid)),
    ];
    for (i, (answer, want)) in rows.into_iter().enumerate() {
        let a = asked(
            &format!("row{i}"),
            false,
            false,
            &[("container.ready", answer)],
        );
        assert_eq!(a.got, want);
        assert_eq!(a.ops, ["container.ready"], "asked once");
        // How the block has it judged goes with the wait.
        assert!(
            a.sent
                .iter()
                .any(|l| l.contains(r#""by":{"probe":"log:up"}"#)),
            "{:?}",
            a.sent
        );
    }
}

/// An engine from before the op: the plan's own check decides, except for a command, which nothing else can run.
#[test]
fn an_older_engine_leaves_it_to_the_plan_and_says_what_it_cannot_run() {
    let old = || {
        let m = "a frame that does not parse: unknown variant `container.ready`, expected one of …";
        [("container.ready", refused("invalid", m))]
    };
    assert_eq!(asked("old", false, false, &old()).got, Ok(Readied::Unsaid));
    let Err(NotReady::Broken(why)) = asked("oldexec", true, false, &old()).got else {
        panic!("a command it cannot run is no pass");
    };
    assert!(why.contains("doze containers install"), "{why}");
}

/// The container's process begins a while after it is waited for (its VM is starting): asked again until it does. The
/// stop an earlier run ended with is not this start's.
#[test]
fn a_container_not_begun_yet_is_asked_for_again() {
    let not_yet = || refused("conflict", "Container shop-pg is not running");
    let exited = |started: u64| {
        view(
            "exited",
            &json!({"started_ms": started, "stopped_by": "docker stop"}),
        )
    };
    let a = asked(
        "again",
        false,
        false,
        &[
            ("container.ready", not_yet()),
            ("container.inspect", exited(900)),
            ("container.ready", not_yet()),
            ("container.inspect", view("waking", &json!({}))),
            ("container.ready", ready("ready", "port 5432", None)),
        ],
    );
    assert_eq!(a.got, Ok(Readied::Checked));
    let stopped = asked(
        "stopped",
        false,
        false,
        &[
            ("container.ready", not_yet()),
            ("container.inspect", exited(1200)),
        ],
    );
    assert_eq!(
        stopped.got,
        Err(NotReady::Broken(
            "stopped by docker stop while it was starting".into()
        ))
    );
}

/// One taken up while it runs began before the wait for it: stopped or put to sleep meanwhile, by someone, it is over
/// all the same, and nobody waits out the rest of its time.
#[test]
fn one_ended_by_someone_while_it_is_waited_for_is_over() {
    let ended = || refused("conflict", "Container shop-pg ended while it was starting");
    let rows = [
        (
            view(
                "exited",
                &json!({"started_ms": 10, "finished_ms": 1500, "stopped_by": "docker stop"}),
            ),
            "stopped by docker stop while it was starting",
        ),
        (
            view("asleep", &json!({"started_ms": 10, "slept_at_ms": 1500})),
            "put to sleep while it was starting",
        ),
    ];
    for (i, (then, why)) in rows.into_iter().enumerate() {
        let lines = [("container.ready", ended()), ("container.inspect", then)];
        let a = asked(&format!("over{i}"), false, false, &lines);
        assert_eq!(a.got, Err(NotReady::Broken(why.into())));
    }
    // What it did before the wait is not this start's: asleep, about to be woken.
    let before = view("asleep", &json!({"started_ms": 10, "slept_at_ms": 900}));
    let a = asked(
        "slept",
        false,
        false,
        &[
            ("container.ready", ended()),
            ("container.inspect", before),
            ("container.ready", ready("ready", "port 5432", None)),
        ],
    );
    assert_eq!(a.got, Ok(Readied::Checked));
}

/// An answer that says it is still starting settles nothing.
#[test]
fn one_still_starting_is_asked_for_again() {
    let a = asked(
        "starting",
        false,
        false,
        &[
            ("container.ready", ready("starting", "port 5432", None)),
            ("container.ready", ready("ready", "port 5432", None)),
        ],
    );
    assert_eq!(a.got, Ok(Readied::Checked));
    assert_eq!(a.ops, ["container.ready"; 2]);
}

/// An engine that settles nothing in all the time there is: a container that runs is late, and so left to run.
#[test]
fn one_the_engine_never_settles_is_late_while_it_runs() {
    let given_up = |tag: &str, phase: &str| {
        let lines = [
            ("container.ready", refused("conflict", "not running")),
            ("container.inspect", view("waking", &json!({}))),
            ("container.inspect", view(phase, &json!({}))),
        ];
        asked_for(tag, (false, false, Duration::ZERO), &lines).got
    };
    let late = given_up("runs", "running");
    assert!(matches!(late, Err(NotReady::Late(_))), "{late:?}");
    let broken = given_up("gone", "exited");
    assert!(matches!(broken, Err(NotReady::Broken(_))), "{broken:?}");
}

/// Nobody waits any more: it stops asking.
#[test]
fn a_wait_that_is_over_asks_no_more() {
    let a = asked(
        "over",
        false,
        true,
        &[
            ("container.ready", refused("conflict", "not running")),
            ("container.inspect", view("exited", &json!({}))),
        ],
    );
    assert!(a.got.is_err());
    assert_eq!(a.ops, ["container.ready", "container.inspect"]);
}
