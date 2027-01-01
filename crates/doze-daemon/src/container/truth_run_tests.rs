//! `truth_run.rs` against the scripted engine: a sleep or an off checked in the engine afterwards (the divergence the
//! owner met: post's daemon said `mail` asleep, the engine ran post-mail, and `sleep mail` changed nothing), and the
//! follower's looks and events.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::truth::Asked;
use super::truth_run::{Added, after_look, follow_once};
use super::{ContainerPlanner, Containers};
use doze_containers_client::fake::FakeEngine;
use serde_json::json;
use std::collections::BTreeMap;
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

pub(super) struct Scratch(pub(super) PathBuf);

impl Scratch {
    pub(super) fn new(tag: &str) -> Scratch {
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
        "created_ms": 1, "request": {"labels": {"dev.doze.stack": "post", "dev.doze.block": "mail"}}, "sleep": {"rule": "never"}})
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
        // Seen in use: the stack had it reaped, the engine awake. It is put to sleep there.
        (
            "awake behind a reaped instance",
            Asked::Sleep,
            "running",
            Some("asleep"),
            ok,
            &told("container.sleep"),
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
            &told("container.sleep"),
        ),
        // Off: asleep is not enough, a connection would wake it.
        (
            "off, asleep",
            Asked::Off,
            "asleep",
            Some("exited"),
            ok,
            &told("container.stop"),
        ),
        (
            "off, awake",
            Asked::Off,
            "running",
            Some("exited"),
            ok,
            &told("container.stop"),
        ),
    ];
    for row in rows {
        check(row);
    }
}

/// What is asked of an engine that is told to end it: what it says first, when the container began, and what it says then.
const fn told(op: &'static str) -> [&'static str; 4] {
    [
        "container.inspect",
        "container.inspect",
        op,
        "container.inspect",
    ]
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
        lines.push(answer("container.inspect", &view(before)));
        if asked == Asked::Off {
            lines.push(answer("container.stop", &view(after)));
        } else {
            lines.push(answer("container.sleep", &view(after)));
        }
        lines.push(answer("container.inspect", &view(after)));
    }
    let fake = engine(&s, &lines);
    let p = planner(&s.0, fake.socket());
    let got = block_on(after_look(&p, asked, &|| true));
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

/// A connection woke it, through the stack, between its sleep and the look at it: it is left to whoever waits for it.
#[test]
fn a_sleep_does_not_undo_a_wake_that_came_after_it() {
    let s = Scratch::new("woken");
    let fake = engine(&s, &[answer("container.inspect", &view("running"))]);
    let p = planner(&s.0, fake.socket());
    block_on(after_look(&p, Asked::Sleep, &|| false)).unwrap();
    assert_eq!(fake.ops(), ["container.inspect"], "not put to sleep again");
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
            answer("container.inspect", &view("running")),
            answer("container.sleep", &refused),
            answer("container.inspect", &view("running")),
        ],
    );
    let p = planner(&s.0, fake.socket());
    let e = block_on(after_look(&p, Asked::Sleep, &|| true)).unwrap_err();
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
    let names = Containers::new(vec![Arc::new(planner(&s.0, fake.socket()))]);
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
    assert!(!follow_once(&gone, &Containers::default(), &tx));
}

/// Nothing is added to `all`, or what is, is looked at while the engine `runs`.
fn added_to(all: &Containers, runs: bool) -> Added {
    let there = all.now();
    Added {
        looked_at: there.iter().map(|p| p.want.container.clone()).collect(),
        changes: all.changes(),
        engine_runs: Box::new(move || runs),
    }
}

/// One added while the others are followed is looked at once, by a look of its own; with no engine running it is asleep,
/// and nobody dials, which would start one.
#[test]
fn one_added_later_is_looked_at_and_starts_no_engine() {
    use super::truth::Seen;
    let s = Scratch::new("added");
    let (fake, all) = two(&s);
    fake.answer(&always(
        "container.inspect",
        "post-push",
        &[named("post-push", "asleep", "ready")],
    ))
    .unwrap();
    runtime().block_on(async {
        for (runs, looks) in [(false, 0), (true, 1)] {
            let e = stack(&s, &all);
            all[1].heard(Seen::Unknown);
            let listed = Containers::new(vec![all[0].clone()]);
            let (_tx, rx) = tokio::sync::mpsc::unbounded_channel();
            let added = added_to(&listed, runs);
            let task = tokio::spawn(super::truth_run::settle_all(
                e.clone(),
                listed.clone(),
                rx,
                added,
            ));
            let before = fake.ops().len();
            listed.add(all[1].clone()).await;
            until("the added one is heard", || all[1].seen() == Seen::Asleep).await;
            assert_eq!(fake.ops().len() - before, looks, "engine runs: {runs}");
            task.abort();
        }
    });
}

/// An engine that hangs, or fails, says nothing by itself of what a look missed: it is looked at again, and not any more
/// once all is known. Whoever looked: the follower, or a verb.
#[test]
fn one_that_a_look_did_not_learn_is_looked_at_again() {
    use super::truth::Seen;
    for by_a_verb in [false, true] {
        let s = Scratch::new("again");
        let (fake, all) = two(&s);
        let fails = json!({"err": {"code": "internal", "message": "the disk is full"}});
        let says = |frame| {
            let line = always("container.inspect", "post-push", &[frame]);
            fake.answer(&line).unwrap();
        };
        says(fails);
        runtime().block_on(async {
            let e = stack(&s, &all[1..]);
            all[1].heard(Seen::Asleep);
            let listed = Containers::new(vec![all[1].clone()]);
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            let added = added_to(&listed, true);
            let task = tokio::spawn(super::truth_run::settle_all(e.clone(), listed, rx, added));
            tokio::time::sleep(Duration::from_millis(50)).await;
            match by_a_verb {
                true => super::truth_run::hear(&e, &all[1]).await,
                false => tx.send("post-push".into()).unwrap(),
            }
            until("nobody knows", || all[1].seen() == Seen::Unknown).await;
            says(named("post-push", "asleep", "ready"));
            until("it is heard again", || all[1].seen() == Seen::Asleep).await;
            let looks = fake.ops().len();
            tokio::time::sleep(Duration::from_millis(4500)).await;
            assert_eq!(fake.ops().len(), looks, "nothing polls when all is well");
            task.abort();
        });
    }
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

/// Waits until `f` holds.
async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..500 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(f(), "never happened: {what}");
}

/// `name` as the engine has it: its phase, and how ready it is.
fn named(name: &str, phase: &str, ready: &str) -> serde_json::Value {
    let mut v = view(phase);
    v["ok"]["container"]["name"] = json!(name);
    v["ok"]["container"]["request"]["labels"]["dev.doze.block"] =
        name.trim_start_matches("post-").into();
    v["ok"]["container"]["ready"] =
        json!({"state": ready, "probe": "port 8025", "within_ms": 60000});
    v
}

/// What the engine answers `op` on `name` with, each time.
pub(super) fn always(op: &str, name: &str, frames: &[serde_json::Value]) -> String {
    json!({"on": op, "when": {"container": name}, "repeat": true, "frames": frames}).to_string()
}

/// An engine with a `mail` that is starting, whose wait is never answered, and a `push` asleep; and their planners.
pub(super) fn two(s: &Scratch) -> (FakeEngine, [Arc<ContainerPlanner>; 2]) {
    // The slow one is starting, and its wait is never answered.
    let slow = named(NAME, "running", "starting");
    let quick = named("post-push", "asleep", "ready");
    let fake = engine(
        s,
        &[
            always("container.inspect", NAME, &[slow]),
            always("container.ready", NAME, &[]),
            always("container.inspect", "post-push", &[quick]),
        ],
    );
    // A process that runs and does nothing stands for `doze __container`.
    let program = s.0.join("container.sh");
    doze_os::fs::write_script(&program, "#!/bin/sh\nexec sleep 60\n").unwrap();
    let prepared = |block: &str| {
        let mut p = planner(&s.0, fake.socket());
        p.want.block = block.into();
        p.want.container = format!("post-{block}");
        p.program = program.clone();
        *p.ready.lock().unwrap() = Some(super::engine::Prepared {
            id: "5ea7".into(),
            private: crate::container::request::Private::at(1),
        });
        Arc::new(p)
    };
    let all = [prepared("mail"), prepared("push")];
    (fake, all)
}

/// One container is brought together by one task at a time, and once more when it was named meanwhile.
#[test]
fn one_at_a_time_and_once_more_when_named_again() {
    let s = Scratch::new("bring");
    let (_fake, all) = two(&s);
    runtime().block_on(async {
        let e = stack(&s, &all);
        let mut b = super::truth_run::Bringing::default();
        for _ in 0..3 {
            b.begin(&e, &all[0]);
        }
        b.begin(&e, &all[1]);
        assert_eq!(b.tasks.len(), 2, "one for each");
        let mut ended = 0;
        while let Some(over) = b.tasks.join_next_with_id().await {
            b.end(&e, over.unwrap().0);
            ended += 1;
        }
        assert_eq!(ended, 3, "the first once more, and no more than that");
    });
}

/// Two containers, one whose adoption lasts: what happens to the other is acted on meanwhile, and what happened to the
/// first is acted on once its own is over.
#[test]
fn a_slow_adoption_holds_up_no_other_container() {
    use super::truth::Seen;
    let s = Scratch::new("two");
    let (fake, all) = two(&s);
    let listed = Containers::new(all.to_vec());
    runtime().block_on(async {
        let e = stack(&s, &all);
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(super::truth_run::settle_all(
            e.clone(),
            listed.clone(),
            rx,
            added_to(&listed, true),
        ));
        tx.send(NAME.into()).unwrap();
        let waited = || fake.ops().iter().any(|o| o == "container.ready");
        until("the adoption waits", waited).await;
        tx.send("post-push".into()).unwrap();
        until("the other is heard", || all[1].seen() == Seen::Asleep).await;
        // Named again while its adoption is under way: heard, and one start only.
        fake.answer(&always(
            "container.inspect",
            NAME,
            &[named(NAME, "asleep", "ready")],
        ))
        .unwrap();
        tx.send(NAME.into()).unwrap();
        until("it is heard too", || all[0].seen() == Seen::Asleep).await;
        let waits = || {
            let ops = fake.ops();
            ops.iter().filter(|o| *o == "container.ready").count()
        };
        assert_eq!(waits(), 1, "one in flight");
        // A stop during the adoption ends it at once, and nothing adopts it again: it is asleep.
        let stop = e.stop("mail", doze_engine::Cause::Command);
        tokio::time::timeout(Duration::from_secs(5), stop)
            .await
            .unwrap()
            .unwrap();
        until("its start is over", || {
            e.get("mail").unwrap().state == doze_engine::State::Reaped
        })
        .await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(waits(), 1, "not taken up again");
        e.shutdown().await;
        task.abort();
        // The engine goes, and with it the call the wait's thread is in.
        drop(fake);
    });
}

/// A phase takes a moment to be heard: a container heard asleep has woken since. Its instance is stopped only when a
/// look now says the same of the run there is. The second connection of a pool did that to the first one's wake.
#[test]
fn a_phase_heard_late_stops_no_run() {
    use super::truth::Seen;
    let s = Scratch::new("stale");
    let (fake, all) = two(&s);
    let up = named("post-push", "running", "ready");
    for op in ["container.inspect", "container.ready"] {
        fake.answer(&always(op, "post-push", std::slice::from_ref(&up)))
            .unwrap();
    }
    runtime().block_on(async {
        let e = stack(&s, &all);
        e.wake("push", doze_engine::Cause::Connection)
            .await
            .unwrap();
        let run = e.run_of("push");
        assert!(run.is_some());
        all[1].heard(Seen::Asleep);
        super::align(&e, &all, "push", false).await;
        assert_eq!(e.run_of("push"), run, "it runs on");
        assert_eq!(all[1].seen(), Seen::Awake, "and is heard as it is");
        // Asleep now too: its instance goes.
        let slept = named("post-push", "asleep", "ready");
        fake.answer(&always("container.inspect", "post-push", &[slept]))
            .unwrap();
        all[1].heard(Seen::Asleep);
        super::align(&e, &all, "push", false).await;
        assert_eq!(e.run_of("push"), None);
        e.shutdown().await;
        drop(fake);
    });
}

/// The same heard late of one that is not ready: starting, or late and still setting itself up. Stopped there it would
/// come up the next time with half its data, so neither the stop nor the next connection takes its run from it.
#[test]
fn a_phase_heard_late_stops_no_container_that_sets_itself_up() {
    use super::truth::Seen;
    let mut late = named("post-push", "running", "not-ready");
    late["ok"]["container"]["ready"]["setting_up"] = json!(true);
    let rows = [
        (named("post-push", "running", "starting"), Seen::Starting),
        (late, Seen::Late),
    ];
    for (now, seen) in rows {
        let s = Scratch::new("setting-up");
        let (fake, all) = two(&s);
        let up = named("post-push", "running", "ready");
        for op in ["container.inspect", "container.ready"] {
            fake.answer(&always(op, "post-push", std::slice::from_ref(&up)))
                .unwrap();
        }
        runtime().block_on(async {
            let e = stack(&s, &all);
            e.wake("push", doze_engine::Cause::Connection)
                .await
                .unwrap();
            let run = e.run_of("push");
            assert!(run.is_some());
            fake.answer(&always("container.inspect", "post-push", &[now]))
                .unwrap();
            // The second connection of a pool, and the follower: both on the sleep before this run.
            for _ in 0..2 {
                all[1].heard(Seen::Asleep);
                super::align(&e, &all, "push", false).await;
            }
            assert_eq!(e.run_of("push"), run, "{seen:?}: its run goes on");
            assert_eq!(all[1].seen(), seen);
            assert!(!fake.ops().iter().any(|op| op == "container.sleep"));
            e.shutdown().await;
            drop(fake);
        });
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
    let e = {
        let _here = runtime().enter();
        stack(&s, &none)
    };
    block_on(after_verb(&e, &none, "mail", Asked::Sleep)).unwrap();
    let fake = engine(
        &s,
        &[
            answer("container.inspect", &view("running")),
            answer("container.inspect", &view("running")),
            answer("container.sleep", &view("asleep")),
            answer("container.inspect", &view("asleep")),
        ],
    );
    let all = [Arc::new(planner(&s.0, fake.socket()))];
    block_on(after_verb(&e, &all, "push", Asked::Sleep)).unwrap();
    assert!(fake.ops().is_empty(), "not a container of the stack");
    block_on(after_verb(&e, &all, "mail", Asked::Sleep)).unwrap();
    assert_eq!(
        fake.ops(),
        [
            "container.inspect",
            "container.inspect",
            "container.sleep",
            "container.inspect"
        ]
    );
}
