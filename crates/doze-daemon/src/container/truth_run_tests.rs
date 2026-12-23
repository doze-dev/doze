//! `truth_run.rs` against the scripted engine: a sleep or an off checked in the engine afterwards (the divergence the
//! owner met: post's daemon said `mail` asleep, the engine ran post-mail, and `sleep mail` changed nothing), and the
//! follower's looks and events.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::ContainerPlanner;
use super::truth::Asked;
use super::truth_run::{after_look, follow_once};
use doze_containers_client::fake::FakeEngine;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HELLO: &str = r#"{"hello": {"proto": 1, "version": "0.1.3"}}"#;
const NAME: &str = "post-mail";
const POST: &str = r#"
stack = "post"
container "mail" {
  image = "axllent/mailpit:v1.34.1"
  port  = 8025
}
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("dzs3-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn container(phase: &str) -> serde_json::Value {
    json!({"id": "5ea7000000000000000000000000000000000000000000000000000000000000", "name": NAME,
        "image": "axllent/mailpit:v1.34.1", "image_digest":
        "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": phase,
        "created_ms": 1, "request": {}, "sleep": {"rule": "never"}})
}

fn answer(op: &str, frame: &serde_json::Value) -> String {
    json!({"on": op, "frames": [frame]}).to_string()
}

fn view(phase: &str) -> serde_json::Value {
    json!({"ok": {"container": container(phase)}})
}

fn engine(s: &Scratch, lines: &[String]) -> FakeEngine {
    let mut all = vec![HELLO.to_owned()];
    all.extend_from_slice(lines);
    FakeEngine::start(&s.0.join("run"), &all.join("\n")).unwrap()
}

/// Post's `mail`, its engine at `socket`.
fn planner(dir: &Path, socket: &Path) -> ContainerPlanner {
    let path = dir.join("doze.hcl").to_string_lossy().into_owned();
    let env = BTreeMap::from([(
        "DOZE_HOME".to_owned(),
        dir.join("home").to_string_lossy().into_owned(),
    )]);
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(POST, &path, o, false)
    })
    .unwrap();
    let i = cfg.instance("mail").unwrap().clone();
    let p = ContainerPlanner::new(&cfg, &i, "doze".into()).unwrap();
    ContainerPlanner {
        socket: socket.to_owned(),
        ..p
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    runtime().block_on(f)
}

/// What `sleep mail` and `off mail` leave the engine with, once the stack has done them: each row is what the engine
/// has the container doing before and after it is told, and what the daemon then answers.
#[test]
fn a_sleep_or_an_off_is_what_the_engine_then_says() {
    let ok = Ok::<(), &str>(());
    let still_awake =
        Err("post-mail is still awake in the containers engine after putting it to sleep");
    let rows: [Row; 6] = [
        // The owner's case: the stack had it reaped, the engine awake. It is put to sleep there.
        (
            "awake behind a reaped instance",
            Asked::Sleep,
            "running",
            Some("asleep"),
            ok,
            &["container.inspect", "container.sleep", "container.inspect"],
        ),
        (
            "asleep already",
            Asked::Sleep,
            "asleep",
            None,
            ok,
            &["container.inspect"],
        ),
        (
            "stopped",
            Asked::Sleep,
            "exited",
            None,
            ok,
            &["container.inspect"],
        ),
        // The engine answers, and still has it awake: said, never "went to sleep".
        (
            "the engine keeps it awake",
            Asked::Sleep,
            "running",
            Some("running"),
            still_awake,
            &["container.inspect", "container.sleep", "container.inspect"],
        ),
        // Off: asleep is not enough, a connection would wake it.
        (
            "off, asleep",
            Asked::Off,
            "asleep",
            Some("exited"),
            ok,
            &[
                "container.inspect",
                "container.inspect",
                "container.stop",
                "container.inspect",
            ],
        ),
        (
            "off, awake",
            Asked::Off,
            "running",
            Some("exited"),
            ok,
            &[
                "container.inspect",
                "container.inspect",
                "container.stop",
                "container.inspect",
            ],
        ),
    ];
    for row in rows {
        check(row);
    }
}

/// One row of [`a_sleep_or_an_off_is_what_the_engine_then_says`]: the case, the verb, the engine's phase before
/// and after it is told (none: it is not told), the answer, and the ops asked.
type Row<'a> = (
    &'a str,
    Asked,
    &'a str,
    Option<&'a str>,
    Result<(), &'a str>,
    &'a [&'a str],
);

fn check((case, asked, before, after, want, ops): Row) {
    let s = Scratch::new("after");
    let mut lines = vec![answer("container.inspect", &view(before))];
    if let Some(after) = after {
        if asked == Asked::Off {
            lines.push(answer("container.inspect", &view(before)));
            lines.push(answer("container.stop", &view(after)));
        } else {
            lines.push(answer("container.sleep", &view(after)));
        }
        lines.push(answer("container.inspect", &view(after)));
    }
    let fake = engine(&s, &lines);
    let p = planner(&s.0, fake.socket());
    let got = block_on(after_look(&p, asked));
    assert_eq!(
        got.as_ref().map_err(String::as_str),
        want.as_ref().map_err(|e| *e),
        "{case}"
    );
    assert_eq!(fake.ops(), ops, "{case}");
    // What the stack then says of it is what the engine had it doing at the last look.
    let last = super::truth::Seen::of(Some(phase(after.unwrap_or(before))));
    assert_eq!(p.seen(), last, "{case}");
}

fn phase(word: &str) -> doze_containers_proto::control::ContainerPhase {
    serde_json::from_value(json!(word)).unwrap()
}

/// With nothing following them, containers are asleep while the engine's daemon does not run (nothing of it runs) and
/// unknown while it runs: never the last phase heard.
#[test]
fn unfollowed_is_asleep_without_an_engine_and_unknown_with_one() {
    use super::truth::Seen;
    assert_eq!(super::truth_run::lost_seen(false), Seen::Asleep);
    assert_eq!(super::truth_run::lost_seen(true), Seen::Unknown);
    let s = Scratch::new("lost");
    let p = planner(&s.0, &s.0.join("none.sock"));
    assert_eq!(p.seen(), Seen::Unknown, "before the first look");
    assert!(p.heard(Seen::Awake));
    assert!(!p.heard(Seen::Awake), "the same phase again is no move");
    assert!(p.heard(super::truth_run::lost_seen(true)));
    assert_eq!(p.seen(), Seen::Unknown);
}

/// The engine refuses: the daemon says so, with the engine's reason.
#[test]
fn a_refused_sleep_is_said() {
    let s = Scratch::new("refused");
    let refused = json!({"err": {"code": "internal", "message": "the agent did not answer"}});
    let fake = engine(
        &s,
        &[
            answer("container.inspect", &view("running")),
            answer("container.sleep", &refused),
            answer("container.inspect", &view("running")),
        ],
    );
    let p = planner(&s.0, fake.socket());
    let e = block_on(after_look(&p, Asked::Sleep)).unwrap_err();
    assert_eq!(
        e,
        "post-mail is still awake in the containers engine: putting post-mail to sleep: the agent did not answer"
    );
}

/// The follower looks at every container when it connects, then at each one an event names, and at no other.
#[test]
fn the_follower_looks_at_each_container_then_follows_its_events() {
    let s = Scratch::new("follow");
    let events = json!({"on": "events", "frames": [{"ok": {"done": {}}}]}).to_string();
    let fake = Arc::new(engine(&s, &[events]));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let names = BTreeSet::from([NAME.to_owned()]);
    let ended = Arc::new(Mutex::new(None));
    let (socket, done) = (fake.socket().to_owned(), ended.clone());
    let t = std::thread::spawn(move || {
        *done.lock().unwrap() = Some(follow_once(&socket, &names, &tx));
    });
    let until = Instant::now() + Duration::from_secs(10);
    while fake.open("events") == 0 {
        assert!(Instant::now() < until, "the events stream");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        rx.try_recv().ok().as_deref(),
        Some(NAME),
        "a look at connecting"
    );
    let mut other = container("running");
    other["name"] = json!("shop-search");
    for (seq, c) in [(1, other), (2, container("running"))] {
        let mut ev = c;
        ev["event"] = json!("container");
        ev["seq"] = json!(seq);
        ev["at_ms"] = json!(1);
        assert_eq!(fake.push("events", &json!({"event": ev})), 1);
    }
    let got = block_on(async { tokio::time::timeout(Duration::from_secs(10), rx.recv()).await });
    assert_eq!(got.unwrap().as_deref(), Some(NAME));
    assert!(
        rx.try_recv().is_err(),
        "another stack's container is not looked at"
    );
    // The daemon's end: the next event ends the follow.
    drop(rx);
    let mut ev = container("asleep");
    ev["event"] = json!("container");
    ev["seq"] = json!(3);
    ev["at_ms"] = json!(1);
    fake.push("events", &json!({"event": ev}));
    t.join().unwrap();
    assert_eq!(*ended.lock().unwrap(), Some(true));
    // With nothing answering, it says it did not connect.
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let gone = s.0.join("none").join("engine.sock");
    assert!(!follow_once(&gone, &BTreeSet::new(), &tx));
}

/// The stack's engine over `all`.
fn stack(s: &Scratch, all: &[Arc<ContainerPlanner>]) -> doze_engine::Engine {
    let mut b = doze_engine::Engine::builder("post", s.0.join("data"));
    for p in all {
        b = b.service(doze_engine::Service::planned(&p.want.block, p.clone()));
    }
    b.build().unwrap()
}

/// An adoption that fails has the container put to sleep in the engine, so that nothing of the stack's runs behind its
/// back; but never one that is still starting, or late: it may be in the middle of its first start.
#[test]
fn an_adoption_that_fails_stops_no_container_that_is_not_ready() {
    use super::truth::Fix;
    let not_ready = |state: &str| {
        let mut v = view("running");
        v["ok"]["container"]["ready"] =
            json!({"state": state, "probe": "port 8025", "within_ms": 1000});
        v
    };
    let rows = [
        ("starting", not_ready("starting"), false),
        ("late", not_ready("not-ready"), false),
        ("ready", not_ready("ready"), true),
    ];
    for (case, then, slept) in rows {
        let s = Scratch::new(case);
        // Nothing answers what the start needs, so the stack cannot take it up.
        let lines = [
            answer("container.inspect", &then),
            answer("container.sleep", &view("asleep")),
        ];
        let fake = engine(&s, &lines);
        let all = [Arc::new(planner(&s.0, fake.socket()))];
        let failing = ContainerPlanner {
            socket: s.0.join("none.sock"),
            ..planner(&s.0, fake.socket())
        };
        let e = {
            let _here = runtime().enter();
            stack(&s, &[Arc::new(failing)])
        };
        let why = runtime()
            .block_on(super::truth_run::apply(&e, &all[0], Fix::Adopt))
            .unwrap_err();
        let asked = fake.ops().iter().any(|op| op == "container.sleep");
        assert_eq!(asked, slept, "{case}: {why}");
    }
}

/// The check after a verb asks the engine only while its daemon runs (it holds `daemon.lock` beside its socket, as
/// the scripted one does): a dial would start one launchd holds the socket of, and with none running no container of
/// the stack is up.
#[test]
fn the_check_asks_only_an_engine_that_runs() {
    use super::truth_run::after_verb;
    let s = Scratch::new("runs");
    let none = [Arc::new(planner(
        &s.0,
        &s.0.join("idle").join("engine.sock"),
    ))];
    block_on(after_verb(&none, "mail", Asked::Sleep)).unwrap();
    let fake = engine(
        &s,
        &[
            answer("container.inspect", &view("running")),
            answer("container.sleep", &view("asleep")),
            answer("container.inspect", &view("asleep")),
        ],
    );
    let all = [Arc::new(planner(&s.0, fake.socket()))];
    block_on(after_verb(&all, "push", Asked::Sleep)).unwrap();
    assert!(fake.ops().is_empty(), "not a container of the stack");
    block_on(after_verb(&all, "mail", Asked::Sleep)).unwrap();
    assert_eq!(
        fake.ops(),
        ["container.inspect", "container.sleep", "container.inspect"]
    );
}
