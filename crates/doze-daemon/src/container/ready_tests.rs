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
    decided(tag, Decides::Engine, (exec, over, patience), lines)
}

/// [`asked_for`], of a container that `decides` makes ready.
fn decided(
    tag: &str,
    decides: Decides,
    how: (bool, bool, Duration),
    lines: &[(&str, Value)],
) -> Asked {
    first_of(tag, (decides, None), how, lines).0
}

/// [`decided`]; `first`: the port that a first start needs open. And whether that is finished.
fn first_of(
    tag: &str,
    (decides, first): (Decides, Option<u16>),
    (exec, over, patience): (bool, bool, Duration),
    lines: &[(&str, Value)],
) -> (Asked, Option<Known>) {
    let dir = std::env::temp_dir().join(format!("dzr-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut script = vec![r#"{"hello": {"proto": 1, "version": "0.1.0"}}"#.to_owned()];
    script.extend(
        lines
            .iter()
            .map(|(on, frame)| json!({"on": on, "frames": [frame]}).to_string()),
    );
    let fake = FakeEngine::start(&dir, &script.join("\n")).unwrap();
    let mut wait = Wait {
        socket: fake.socket().to_owned(),
        name: NAME.into(),
        exec,
        judged: ReadyAsk {
            probe: Some("log:up".into()),
            within_ms: None,
        },
        decides,
        first: first.map(Shows::Port),
        block: "db".into(),
        began: Arc::default(),
        patience,
        since_ms: 1000,
        until: Instant::now() + patience,
        over: Arc::new(AtomicBool::new(over)),
    };
    let got = wait.finished();
    let finished = got.as_ref().ok().map(|(_, finished)| *finished);
    let out = Asked {
        got: got.map(|(said, _)| said),
        ops: fake.ops(),
        sent: fake.seen(),
    };
    drop(fake);
    let _ = std::fs::remove_dir_all(&dir);
    (out, finished)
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

fn of_two(state: &str, probe: &str, listening: &[u16]) -> Value {
    let why = (state == "not-ready").then_some("ports 5672 and 15672 do not listen");
    view(
        "running",
        &json!({"listening": listening,
            "ready": {"state": state, "probe": probe, "within_ms": 60000, "why": why}}),
    )
}

/// It is ready with its main port, and nothing more is asked, whatever the other does.
#[test]
fn a_container_is_ready_with_its_main_port() {
    let main = Decides::Port(5672);
    for (tag, open) in [("one", &[5672][..]), ("both", &[5672, 15672])] {
        let answer = of_two("ready", "port 5672 or 15672", open);
        let lines = [("container.ready", answer)];
        let a = decided(tag, main, (false, false, Duration::from_secs(5)), &lines);
        assert_eq!(a.got, Ok(Readied::Checked));
        assert_eq!(a.ops, ["container.ready"]);
    }
}

/// The other port is there first: the engine is asked to look at both until the main one listens, and then as before.
#[test]
fn a_port_that_is_there_before_the_main_one_makes_nothing_ready() {
    let main = Decides::Port(5672);
    let (either, both) = ("port 5672 or 15672", "ports 5672 and 15672");
    let first = || ("container.ready", of_two("ready", either, &[15672]));
    let silent = || ("container.ready", refused("internal", "nothing yet"));
    let look = |open: &[u16]| ("container.inspect", of_two("starting", both, open));
    let lines = [
        first(),
        silent(),
        look(&[15672]),
        silent(),
        look(&[5672, 15672]),
        ("container.ready", of_two("ready", either, &[5672, 15672])),
    ];
    let patience = (false, false, Duration::from_secs(10));
    let a = decided("second", main, patience, &lines);
    assert_eq!(a.got, Ok(Readied::Checked));
    let by = |l: &String| l.contains(r#""by":{"probe":"port""#);
    assert_eq!(a.sent.iter().filter(|l| by(l)).count(), 2, "{:?}", a.sent);
    assert!(a.sent.last().unwrap().contains(r#""probe":"log:up""#));
    // In the time it has, it never came.
    let late = [
        first(),
        ("container.ready", of_two("not-ready", both, &[15672])),
    ];
    let a = decided("never", main, patience, &late);
    assert!(matches!(a.got, Err(NotReady::Late(_))), "{:?}", a.got);
}

/// An answer that settles nothing comes at once here, and is not asked for again and again.
#[test]
fn an_engine_that_answers_at_once_is_not_asked_all_the_time() {
    let mut lines = vec![(
        "container.ready",
        of_two("ready", "port 5672 or 15672", &[15672]),
    )];
    let all = of_two("ready", "ports 5672 and 15672", &[15672]);
    lines.resize(200, ("container.ready", all));
    let patience = (false, false, Duration::from_secs(1));
    let a = decided("spin", Decides::Port(5672), patience, &lines);
    assert!(a.got.is_err(), "{:?}", a.got);
    let asked = a.ops.iter().filter(|op| *op == "container.ready").count();
    assert!((2..=8).contains(&asked), "{asked} times in a second");
}

/// Nobody can tell of a UDP port, and no port beside it is waited for.
#[test]
fn a_container_whose_main_port_carries_udp_is_ready_as_it_runs() {
    let lines = [
        ("container.inspect", view("waking", &json!({}))),
        ("container.inspect", of_two("starting", "port 8080", &[])),
    ];
    let patience = (false, false, Duration::from_secs(5));
    let a = decided("udp", Decides::Running, patience, &lines);
    assert_eq!(a.got, Ok(Readied::Running));
    assert_eq!(a.ops, ["container.inspect", "container.inspect"]);
}

const CHECK: &str = "exec /bin/sh -c pg_isready -U app";

/// The server that runs an image's scripts passes the check on its own socket. The first start is finished once the port is
/// open as well, and the check passes once more: that is another server.
#[test]
fn a_first_start_is_finished_with_its_port_and_its_check() {
    let passes = |open: &[u16]| ("container.ready", of_two("ready", CHECK, open));
    let silent = || ("container.ready", refused("internal", "nothing yet"));
    let look = |open: &[u16]| ("container.inspect", of_two("starting", "port 5432", open));
    let lines = [
        passes(&[]),
        silent(),
        look(&[]),
        silent(),
        look(&[5432]),
        ("container.ready", of_two("starting", CHECK, &[5432])),
        ("container.ready", of_two("starting", CHECK, &[5432])),
        passes(&[5432]),
    ];
    let first = (Decides::Engine, Some(5432));
    let patience = (true, false, Duration::from_secs(20));
    let (a, finished) = first_of("first", first, patience, &lines);
    assert_eq!((a.got, finished), (Ok(Readied::Checked), Some(Known::Yes)));
    assert_eq!(a.ops.len(), lines.len(), "all of it is needed: {:?}", a.ops);
}

/// One that listens on its loopback alone on purpose, on another port or on a socket is not waited for for ever: its check
/// wins when its time is over, and that does not finish the first start.
#[test]
fn a_check_that_passes_all_the_time_wins_and_finishes_nothing() {
    let passes = || ("container.ready", of_two("ready", CHECK, &[5433]));
    let late = of_two("not-ready", "port 5432", &[5433]);
    let lines = [passes(), ("container.ready", late.clone()), passes()];
    let first = (Decides::Engine, Some(5432));
    let patience = (true, false, Duration::from_secs(20));
    let (a, finished) = first_of("steady", first, patience, &lines);
    assert_eq!(
        (a.got, finished),
        (Ok(Readied::Checked), Some(Known::ByItsCheck))
    );
    // One whose check does not pass by then is late.
    let not = of_two("not-ready", CHECK, &[]);
    let lines = [
        passes(),
        ("container.ready", late),
        ("container.ready", not),
    ];
    let (a, _) = first_of("not", first, patience, &lines);
    assert!(matches!(a.got, Err(NotReady::Late(_))), "{:?}", a.got);
}

/// With an engine that does not say what listens it is awake with its check, and not known to be finished.
#[test]
fn an_engine_that_cannot_tell_of_ports_goes_by_the_check() {
    let lines = [
        ("container.ready", ready("ready", CHECK, None)),
        ("container.ready", ready("ready", "running", None)),
        ("container.ready", ready("ready", CHECK, None)),
    ];
    let first = (Decides::Engine, Some(5432));
    let patience = (true, false, Duration::from_secs(5));
    let (a, finished) = first_of("cannot", first, patience, &lines);
    assert_eq!(
        (a.got, finished),
        (Ok(Readied::Checked), Some(Known::Unseen))
    );
}

/// A check that passed late leaves the port as long as it had itself, and is asked again with that time once more.
#[test]
fn the_port_has_its_own_time() {
    let at_work = |probe: &str| ("container.ready", of_two("starting", probe, &[]));
    // Asked eleven times, its check takes three quarters of a second.
    let mut lines = vec![at_work(CHECK); 11];
    lines.extend([
        ("container.ready", of_two("ready", CHECK, &[])),
        at_work("port 5432"),
        at_work("port 5432"),
        ("container.ready", of_two("not-ready", "port 5432", &[])),
        at_work(CHECK),
        ("container.ready", of_two("ready", CHECK, &[])),
    ]);
    let first = (Decides::Engine, Some(5432));
    let patience = (true, false, Duration::from_millis(1100));
    let (a, finished) = first_of("own", first, patience, &lines);
    assert_eq!(
        (a.got, finished),
        (Ok(Readied::Checked), Some(Known::ByItsCheck))
    );
    assert_eq!(a.ops.len(), lines.len(), "{:?}", a.ops);
}
