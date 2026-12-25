//! A reset of a container block against the scripted engine: what is asked for, what is left, a reset cut short at each
//! step and finished by the next daemon, and an engine that does not answer.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use super::ContainerPlanner;
use crate::reset_note::{Owed, Place};
use crate::{Daemon, StackInfo, admin, resets_owed as owed};
use doze_containers_client::fake::FakeEngine;
use doze_control::Response;
use doze_engine::applied::TaskRecord;
use doze_engine::tasks::TaskSpec;
use doze_engine::{Engine, Service};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(crate) const HELLO: &str = r#"{"hello": {"proto": 1, "version": "0.1.3"}}"#;
pub(crate) const OURS: &str = "5ea7000000000000000000000000000000000000000000000000000000000000";
pub(super) const OTHER: &str = "07be000000000000000000000000000000000000000000000000000000000000";
pub(super) const DRAWN: &str = "a11a000000000000000000000000000000000000000000000000000000000000";
pub(super) const DB: &str = r#"
stack = "shop"
container "db" {
  image = "postgres:17"
  port  = 5432
  volume "data" { path = "/var/lib/postgresql/data" }
}
"#;

pub(super) struct Scratch(pub(super) PathBuf);

impl Scratch {
    pub(super) fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("dzs5-{tag}-{}", std::process::id()));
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

/// `src`'s `db` in the project `dir/shop`, doze's home and its engine's socket under `dir`.
pub(super) fn planner(dir: &Path, src: &str) -> Arc<ContainerPlanner> {
    planner_in(dir, "shop", src)
}

/// The same in the project's folder `dir/project`.
pub(super) fn planner_in(dir: &Path, project: &str, src: &str) -> Arc<ContainerPlanner> {
    std::fs::create_dir_all(dir.join(project)).unwrap();
    let path = dir.join(project).join("doze.hcl");
    let path = path.to_string_lossy().into_owned();
    let env = BTreeMap::from([(
        "DOZE_HOME".to_owned(),
        dir.join("home").to_string_lossy().into_owned(),
    )]);
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(src, &path, o, false)
    })
    .unwrap();
    let i = cfg.instance("db").unwrap().clone();
    let p = ContainerPlanner::new(&cfg, &i, "doze".into()).unwrap();
    Arc::new(ContainerPlanner {
        socket: dir.join("run/engine.sock"),
        ..p
    })
}

/// The project's own record of what ran.
pub(super) fn state_of(p: &ContainerPlanner) -> PathBuf {
    p.dir.join(".doze/state.json")
}

pub(super) fn task(name: &str, needs: &str) -> Service {
    Service::task(name, TaskSpec::new(["/bin/sh", "-c", "exit 0"], ".")).needs(needs)
}

/// A daemon of a stack with `db`, `migrate` (needs db), `seed` (needs migrate) and `lint` (needs nothing).
pub(super) fn daemon(dir: &Path, src: &str) -> (Daemon, Engine, Arc<ContainerPlanner>) {
    daemon_in(dir, "shop", src)
}

/// The same of the project in `dir/project`.
pub(super) fn daemon_in(
    dir: &Path,
    project: &str,
    src: &str,
) -> (Daemon, Engine, Arc<ContainerPlanner>) {
    let p = planner_in(dir, project, src);
    let e = Engine::builder("shop", dir.join("home/projects").join(project))
        .home(dir.join("home"))
        .state_file(state_of(&p))
        .service(Service::planned("db", p.clone()))
        .service(task("migrate", "db"))
        .service(task("seed", "migrate"))
        .service(Service::task(
            "lint",
            TaskSpec::new(["/bin/sh", "-c", "exit 0"], "."),
        ))
        .build()
        .unwrap();
    let d = Daemon::at(
        e.clone(),
        BTreeMap::new(),
        StackInfo::default(),
        dir.join("admin.sock"),
    )
    .with_containers(crate::container::Containers::new(vec![p.clone()]));
    (d, e, p)
}

pub(crate) fn volume(name: &str, labels: Value, used_by: &[&str]) -> Value {
    json!({"name": name, "bytes": 0, "used_by": used_by, "anonymous": name == DRAWN, "labels": labels})
}

pub(super) fn ours() -> Value {
    json!({"dev.doze.stack": "shop", "dev.doze.block": "db"})
}

pub(super) fn data(used_by: &[&str]) -> Value {
    volume("shop-db-data", ours(), used_by)
}

/// The engine's answer to an inspect of the container `name`, made from `labels`.
pub(super) fn made(id: &str, name: &str, labels: &Value) -> Value {
    json!({"ok": {"container": {"id": id, "name": name, "image": "postgres:17", "image_digest":
        "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "phase": "asleep",
        "created_ms": 1, "request": {"labels": labels}, "sleep": {"rule": "never"}}}})
}

pub(crate) fn on(op: &str, frame: &Value) -> String {
    json!({"on": op, "frames": [frame]}).to_string()
}

pub(crate) fn always(op: &str, frame: &Value) -> String {
    json!({"on": op, "repeat": true, "frames": [frame]}).to_string()
}

pub(crate) fn volumes(all: &[Value]) -> Value {
    json!({"ok": {"volumes": all}})
}

pub(crate) fn done() -> Value {
    json!({"ok": {"done": {}}})
}

pub(crate) fn fault(code: &str, message: &str) -> Value {
    json!({"err": {"code": code, "message": message}})
}

pub(super) fn start(dir: &Path, lines: &[String]) -> FakeEngine {
    let mut all = vec![HELLO.to_owned()];
    all.extend_from_slice(lines);
    FakeEngine::start(&dir.join("run"), &all.join("\n")).unwrap()
}

/// An engine that has db's container (or none) and `before`, does all it is asked, and is left with `after`.
pub(super) fn willing(
    dir: &Path,
    container: bool,
    before: &[Value],
    after: &[Value],
) -> FakeEngine {
    let inspect = match container {
        true => made(OURS, "shop-db", &ours()),
        false => fault("not-found", "no such container: shop-db"),
    };
    start(
        dir,
        &[
            always("container.inspect", &inspect),
            on("volume.list", &volumes(before)),
            on("volume.list", &volumes(before)),
            always("volume.list", &volumes(after)),
            always("container.stop", &done()),
            always("container.remove", &done()),
            always("volume.remove", &done()),
        ],
    )
}

/// The requests for `op` the engine was sent, in order.
pub(crate) fn asked(fake: &FakeEngine, op: &str) -> Vec<Value> {
    fake.seen()
        .iter()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["op"] == op)
        .collect()
}

/// The volumes the engine was asked to remove, in order.
pub(crate) fn removed(fake: &FakeEngine) -> Vec<String> {
    asked(fake, "volume.remove")
        .iter()
        .map(|v| v["name"].as_str().unwrap().to_owned())
        .collect()
}

/// Where a reset of db that is not finished is written down.
pub(super) fn note(e: &Engine) -> PathBuf {
    Place::of(&e.stack()).record("shop-db")
}

/// What a reset of db that was cut short owes, as it stood before anything went.
pub(super) fn owes(e: &Engine) -> Owed {
    Owed {
        folders: vec![e.stack().cluster_dir("db")],
        containers: vec!["shop-db".into()],
        volumes: vec!["shop-db-data".into()],
        stacks: vec!["shop".into()],
        empty: true,
    }
}

pub(super) fn half_done(e: &Engine, owed: &Owed) {
    Place::of(&e.stack()).write(&note(e), "db", owed).unwrap();
}

/// What the record of db's reset says; `None`: there is none.
pub(super) fn still_owed(e: &Engine) -> Option<Owed> {
    let owing = Place::of(&e.stack()).owing("db", Some("shop-db"));
    owing.record.map(|r| r.owed)
}

pub(super) fn ran(e: &Engine, name: &str) {
    let rec = TaskRecord {
        result: "done".into(),
        ..TaskRecord::default()
    };
    e.set_task_record(name, Some(rec));
}

/// The bug: a reset of a container said its data was gone and left its volume, so a database came back with its old
/// rows, and the migrations that made its tables were taken to be done.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_removes_the_container_and_its_volume() {
    let s = Scratch::new("bug");
    let (d, _e, _p) = daemon(&s.0, DB);
    let fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r: Response = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
    let ops = fake.ops();
    assert!(ops.contains(&"container.remove".to_owned()), "{ops:?}");
    assert_eq!(removed(&fake), ["shop-db-data"]);
}

/// The container goes alone, and then each volume the reset owes by name. The engine's own removal of a container's
/// unnamed volumes looks only at who made them, so it would take one another container mounts by name, which the
/// plan has just said is left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_engine_is_never_asked_to_remove_the_containers_volumes_with_it() {
    let s = Scratch::new("alone");
    let (d, _e, _p) = daemon(&s.0, DB);
    let shared = volume(DRAWN, json!({}), &[OURS, OTHER]);
    let fake = start(
        &s.0,
        &[
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            on("volume.list", &volumes(&[data(&[OURS]), shared.clone()])),
            on("volume.list", &volumes(&[data(&[OURS]), shared.clone()])),
            always("volume.list", &volumes(&[shared])),
            always("container.stop", &done()),
            always("container.remove", &done()),
            always("volume.remove", &done()),
        ],
    );
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
    let left = &r.reset.unwrap().leaves[0];
    assert_eq!(
        (left.name.as_str(), left.why.as_str()),
        (DRAWN, "another container mounts it")
    );
    let asked: Vec<Value> = asked(&fake, "container.remove");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["volumes"], false, "{}", asked[0]);
    assert_eq!(removed(&fake), ["shop-db-data"]);
}

/// Every task that ran against the old data, directly or through another task, runs again at its next trigger and says
/// why; one that has nothing to do with it is still done.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tasks_that_ran_against_the_old_data_run_again() {
    let s = Scratch::new("tasks");
    let (d, e, _p) = daemon(&s.0, DB);
    for t in ["migrate", "seed", "lint"] {
        ran(&e, t);
    }
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
    let again = |t: &str| {
        doze_engine::tasks::why_run(
            doze_engine::tasks::Ask::Needed,
            false,
            false,
            "",
            e.task_record(t).as_ref(),
            None,
        )
    };
    assert_eq!(again("migrate").as_deref(), Some("db's data is new"));
    assert_eq!(again("seed").as_deref(), Some("db's data is new"));
    assert_eq!(again("lint"), None);
}

/// The record of what ran does not read: which tasks have to run again could not be written once the data is gone, so
/// nothing is deleted, or even stopped, and the answer names the file. The plan says it too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broken_record_of_what_ran_refuses_the_reset() {
    let s = Scratch::new("broken");
    let (d, e, p) = daemon(&s.0, DB);
    ran(&e, "migrate");
    let state = e.stack().state_file.clone();
    let good = std::fs::read(&state).unwrap();
    std::fs::write(&state, "{\"tasks\": ").unwrap();
    let fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(
        r.error.contains("nothing of db was removed")
            && r.error.contains(&*state.to_string_lossy())
            && r.error.contains("mend it, or move it away"),
        "{}",
        r.error
    );
    let plan = crate::reset_plan::answer(&d, "db").await.reset.unwrap();
    assert!(plan.refused.contains("mend it"), "{plan:?}");
    // One cut short is no further on for it: the last look is before the deleting.
    half_done(&e, &owes(&e));
    let mut said = Vec::new();
    let all = std::slice::from_ref(&p);
    owed::finish(&e, all, owed::START, &mut |l| said.push(l)).await;
    assert!(said[1].contains("mend it"), "{said:?}");
    let ops = fake.ops();
    assert!(
        !ops.iter()
            .any(|o| o.ends_with("remove") || o.ends_with("stop")),
        "{ops:?}"
    );
    drop(fake);
    std::fs::write(&state, good).unwrap();
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(e.task_record("migrate").unwrap().stale, "db's data is new");
}

/// Waits until `path` is there.
async fn there(path: &Path) {
    let from = std::time::Instant::now();
    while !path.exists() {
        assert!(
            from.elapsed().as_secs() < 20,
            "{} never came",
            path.display()
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// A migration still at work when db is reset is stopped, while db still runs, and runs again: left to end by
/// itself it would be `done` for tables that went with the data.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_at_work_during_a_reset_is_stopped_before_the_database_and_runs_again() {
    let s = Scratch::new("atwork");
    let p = planner(&s.0, DB);
    let sh = |line: &str| ["/bin/sh".to_owned(), "-c".into(), line.into()];
    // It ends well whatever it is asked, as a tool that catches SIGTERM to finish its statement does.
    let migrate = "trap 'kill -0 $(cat db.pid) && touch db.was.up; exit 0' TERM; echo >> ran; sleep 2 & wait; exit 0";
    let e = Engine::builder("shop", s.0.join("data"))
        .home(s.0.join("home"))
        .state_file(state_of(&p))
        .service(Service::process(
            "db",
            doze_engine::ProcessSpec::new(sh("echo $$ > db.pid; exec sleep 600"), &s.0),
        ))
        .service(Service::task("migrate", TaskSpec::new(sh(migrate), &s.0)).needs("db"))
        .build()
        .unwrap();
    let sock = s.0.join("admin.sock");
    let d = Daemon::at(e.clone(), BTreeMap::new(), StackInfo::default(), sock)
        .with_containers(crate::container::Containers::new(vec![p]));
    let running = {
        let e = e.clone();
        tokio::spawn(async move { e.wake("migrate", doze_engine::Cause::Connection).await })
    };
    there(&s.0.join("ran")).await;
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(r.reset.unwrap().again, ["migrate"]);
    assert!(running.await.unwrap().is_err(), "it was left to end");
    assert!(s.0.join("db.was.up").exists(), "db was stopped under it");
    let rec = e.task_record("migrate").unwrap();
    assert_eq!(
        (rec.result.as_str(), rec.stale.as_str()),
        ("failed", "db's data is new")
    );
    e.wake("migrate", doze_engine::Cause::Connection)
        .await
        .unwrap();
    let ran = std::fs::read_to_string(s.0.join("ran")).unwrap();
    assert_eq!(ran.lines().count(), 2, "it did not run again");
    e.shutdown().await;
}

/// With no engine to ask, nothing is known to be gone: the reset fails, says so, and leaves the instance as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_engine_that_does_not_answer_fails_the_reset_and_changes_nothing() {
    let s = Scratch::new("none");
    let (d, e, _p) = daemon(&s.0, DB);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(!r.ok, "said the data was gone with no engine to remove it");
    assert!(
        r.error.contains("nothing of db was removed")
            && r.error.contains("no containers engine answers"),
        "{}",
        r.error
    );
    assert!(!e.get("db").unwrap().off && !note(&e).exists());
}

/// A reset that cannot be done is refused before the instance is stopped, and says what is in the way.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_volume_another_container_mounts_refuses_the_reset() {
    let s = Scratch::new("held");
    let (d, e, _p) = daemon(&s.0, DB);
    let fake = start(
        &s.0,
        &[
            on("container.inspect", &made(OURS, "shop-db", &ours())),
            always("container.inspect", &made(OTHER, "psql", &json!({}))),
            always("volume.list", &volumes(&[data(&[OURS, OTHER])])),
        ],
    );
    let r = admin::reset(&d, "db", listed()).await;
    assert_eq!(
        r.error,
        "nothing of db was removed: the volume shop-db-data is mounted by the container psql too: remove that one first (`doze containers rm psql`)"
    );
    let ops = fake.ops();
    assert!(
        !ops.iter()
            .any(|o| o.ends_with("remove") || o.ends_with("stop")),
        "{ops:?}"
    );
    assert!(!e.get("db").unwrap().off && !note(&e).exists());
}

/// Another project folder that gives the same stack name and a container db shares this one's container and volumes:
/// the engine is not even asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_project_that_shares_the_container_refuses_the_reset() {
    let s = Scratch::new("namesake");
    let (d, e, p) = daemon(&s.0, DB);
    let other = s.0.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("doze.hcl"), DB).unwrap();
    doze_projects::update(&p.home.join("projects/other"), |r| {
        r.config = other.join("doze.hcl").to_string_lossy().into_owned();
        r.name = "shop".into();
    })
    .unwrap();
    let fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(
        r.error.contains("nothing of db was removed")
            && r.error.contains(&*other.to_string_lossy()),
        "{}",
        r.error
    );
    assert!(fake.ops().is_empty(), "{:?}", fake.ops());
    assert!(!e.get("db").unwrap().off && !note(&e).exists());
    // On another branch, without db, or with a name it has not been started under: db's data is its own still.
    for now in ["stack = \"shop\"\n", &DB.replace("shop", "shop-two")] {
        std::fs::write(other.join("doze.hcl"), now).unwrap();
        let r = admin::reset(&d, "db", listed()).await;
        assert!(r.error.contains("may be its own too"), "{}", r.error);
        assert!(r.error.contains("starts empty"), "{}", r.error);
        assert!(fake.ops().is_empty(), "{:?}", fake.ops());
    }
    // It has run under that name: nothing is shared now.
    doze_projects::update(&p.home.join("projects/other"), |r| {
        r.name = "shop-two".into();
    })
    .unwrap();
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
}

/// All that these tests' engine has of db's, agreed to.
pub(super) fn listed() -> Option<Vec<String>> {
    agreed(&["shop-db", "shop-db-data", DRAWN])
}

/// The names `all`, as a client sends what a person agreed to.
pub(super) fn agreed(all: &[&str]) -> Option<Vec<String>> {
    Some(all.iter().map(|n| (*n).to_owned()).collect())
}

/// The steps that delete, in their order. `volume.list` is the look at the end, after the two before anything went.
const STEPS: [&str; 4] = [
    "container.stop",
    "container.remove",
    "volume.remove",
    "volume.list",
];

/// An engine that does the steps before `STEPS[at]` and fails that one.
fn failing(dir: &Path, at: usize) -> FakeEngine {
    let had = volumes(&[data(&[OURS]), volume(DRAWN, json!({}), &[OURS])]);
    let gone = fault("internal", "the disk went away");
    let mut lines = vec![
        always("container.inspect", &made(OURS, "shop-db", &ours())),
        on("volume.list", &had),
        on("volume.list", &had),
    ];
    for (i, op) in STEPS.iter().enumerate() {
        let frame = if i < at { done() } else { gone.clone() };
        lines.push(always(op, &frame));
    }
    start(dir, &lines)
}

/// Cut short at each step: never said to be gone, nothing starts on what is left, and the next daemon finishes it,
/// the unnamed volume of a container long removed included. Finishing twice is finishing once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_cut_short_at_any_step_is_finished_by_the_next_daemon() {
    for (at, step) in STEPS.iter().enumerate() {
        let s = Scratch::new(&format!("cut{at}"));
        let (d, e, p) = daemon(&s.0, DB);
        ran(&e, "migrate");
        let fake = failing(&s.0, at);
        let r = admin::reset(&d, "db", listed()).await;
        assert!(
            !r.ok && r.error.contains("the disk went away"),
            "{step}: {}",
            r.error
        );
        assert!(r.reset.is_none(), "{step}: said what it deleted");
        assert!(note(&e).is_file(), "{step}: the reset was forgotten");
        assert!(
            e.get("db").unwrap().off,
            "{step}: put back on half its data"
        );
        let why = p.prepare().unwrap_err();
        assert!(why.contains("`doze reset db` finishes it"), "{step}: {why}");
        // Told before anything goes: with the data half gone it is never `done`.
        let told = e.task_record("migrate").unwrap().stale;
        assert_eq!(told, "db's data is new", "{step}");
        drop(fake);

        // The next daemon: the container is there still, or went before the step that failed.
        let (_d, e, p) = daemon(&s.0, DB);
        let used: &[&str] = if at < 2 { &[OURS] } else { &[] };
        let left = [data(used), volume(DRAWN, json!({}), used)];
        let after = [volume("mine", json!({}), &[])];
        let inspect = match at {
            0 | 1 => made(OURS, "shop-db", &ours()),
            _ => fault("not-found", "no such container"),
        };
        let fake = start(
            &s.0,
            &[
                always("container.inspect", &inspect),
                on("volume.list", &volumes(&left)),
                always("volume.list", &volumes(&after)),
                always("container.stop", &fault("unchanged", "not running")),
                always("container.remove", &done()),
                always("volume.remove", &done()),
            ],
        );
        let mut said = Vec::new();
        for _ in 0..2 {
            owed::finish(&e, std::slice::from_ref(&p), owed::START, &mut |l| {
                said.push(l)
            })
            .await;
        }
        assert_eq!(said.len(), 2, "{step}: {said:?}");
        assert!(
            said[1].starts_with("finished the reset of \"db\""),
            "{said:?}"
        );
        let mut gone = removed(&fake);
        gone.sort();
        assert_eq!(gone, [DRAWN, "shop-db-data"], "{step}");
        assert!(!note(&e).exists(), "{step}");
        assert_eq!(
            e.task_record("migrate").unwrap().stale,
            "db's data is new",
            "{step}"
        );
    }
}

/// db was something else for a while after a reset of it was cut short, and is a container again: the volumes the note
/// owes go, but not the folder it filled meanwhile, which is said to be left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_block_that_is_a_container_again_does_not_lose_what_it_made_meanwhile() {
    let s = Scratch::new("again");
    let (_d, e, p) = daemon(&s.0, DB);
    let folder = e.stack().cluster_dir("db");
    std::fs::create_dir_all(folder.join("base")).unwrap();
    let owed = Owed {
        folders: Vec::new(),
        ..owes(&e)
    };
    half_done(&e, &owed);
    let _fake = start(
        &s.0,
        &[
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            on("volume.list", &volumes(&[data(&[OURS])])),
            always("volume.list", &volumes(&[])),
            always("container.stop", &done()),
            always("container.remove", &done()),
            always("volume.remove", &done()),
        ],
    );
    let mut said = Vec::new();
    let all = std::slice::from_ref(&p);
    owed::finish(&e, all, owed::START, &mut |l| said.push(l)).await;
    assert!(said[1].contains("left folder"), "{said:?}");
    assert!(folder.join("base").is_dir() && !e.get("db").unwrap().off);
}

/// The next daemon with no engine to ask: it says the reset is not finished, keeps the note, and keeps db off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_that_cannot_be_finished_is_said_and_kept_for_later() {
    let s = Scratch::new("later");
    let (_d, e, p) = daemon(&s.0, DB);
    let drawn = Owed {
        volumes: vec![DRAWN.into()],
        ..owes(&e)
    };
    half_done(&e, &drawn);
    for _ in 0..2 {
        let mut said = Vec::new();
        owed::finish(&e, std::slice::from_ref(&p), owed::START, &mut |l| {
            said.push(l)
        })
        .await;
        assert_eq!(said.len(), 2);
        assert!(said[1].contains("could not be finished"), "{said:?}");
        assert!(e.get("db").unwrap().off);
        assert_eq!(still_owed(&e).as_ref(), Some(&drawn));
    }
}

/// An engine that takes the connection and says nothing: the daemon says what it waits for, again and again, and lets
/// the rest of the stack start after its bound, with db off and its name held. The engine is given up on in time, still
/// there and still silent: the reset is said not to be finished, and can be asked for again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_engine_that_says_nothing_does_not_hold_the_stack() {
    let s = Scratch::new("silent");
    let (d, e, p) = daemon(&s.0, DB);
    let p = Arc::new(ContainerPlanner {
        says_within: std::time::Duration::from_millis(900),
        ..ContainerPlanner::clone(&p)
    });
    half_done(&e, &owes(&e));
    std::fs::create_dir_all(s.0.join("run")).unwrap();
    let _silent = std::os::unix::net::UnixListener::bind(s.0.join("run/engine.sock")).unwrap();
    let mut said = Vec::new();
    let all = std::slice::from_ref(&p);
    let from = std::time::Instant::now();
    let left = owed::finish(&e, all, QUICK, &mut |l| said.push(l)).await;
    assert!(from.elapsed().as_secs() < 10, "{:?}", from.elapsed());
    assert_eq!(left.len(), 1);
    assert!(said[0].starts_with("finishing the reset of \"db\""));
    assert!(said[1].starts_with("still finishing the reset"), "{said:?}");
    assert!(
        said.last()
            .unwrap()
            .contains("the rest of the stack starts"),
        "{said:?}"
    );
    assert!(e.get("db").unwrap().off && note(&e).is_file());
    owed::hold(&d, left);
    let on = crate::unary::off(&d, "db", false).await.unwrap_err();
    assert!(on.to_string().contains("is being reset right now"), "{on}");
    free(&d).await;
    assert!(e.get("db").unwrap().off && note(&e).is_file());
}

/// One that only takes longer than the stack waits is finished all the same, and db goes back into the run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_that_outlasts_the_bound_is_finished_behind_the_stack() {
    let s = Scratch::new("slow");
    let (d, e, p) = daemon(&s.0, DB);
    half_done(&e, &owes(&e));
    // Finishing looks once before it deletes: there is no question to answer.
    let fake = start(
        &s.0,
        &[
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            on("volume.list", &volumes(&[data(&[OURS])])),
            always("volume.list", &volumes(&[])),
            always("container.stop", &done()),
            always("container.remove", &done()),
            always("volume.remove", &done()),
        ],
    );
    // The planner is busy (its container being made) until the test lets go.
    let (let_go, busy) = std::sync::mpsc::channel::<()>();
    let (taken, held) = std::sync::mpsc::channel();
    let (other, all) = (p.clone(), [p]);
    let holder = std::thread::spawn(move || {
        let _making = crate::lock(&other.work);
        taken.send(()).unwrap();
        let _ = busy.recv();
    });
    held.recv().unwrap();
    let left = owed::finish(&e, &all, QUICK, &mut |_| {}).await;
    assert_eq!(left.len(), 1);
    owed::hold(&d, left);
    assert!(e.get("db").unwrap().off && removed(&fake).is_empty());
    let_go.send(()).unwrap();
    holder.join().unwrap();
    free(&d).await;
    assert_eq!(removed(&fake), ["shop-db-data"]);
    assert!(!e.get("db").unwrap().off && !note(&e).exists());
}

pub(super) const QUICK: owed::Pace = owed::Pace {
    say_every: std::time::Duration::from_millis(100),
    within: std::time::Duration::from_millis(350),
};

/// Waits until nothing holds db's name.
pub(super) async fn free(d: &Daemon) {
    let from = std::time::Instant::now();
    while d.claim("db", "looked at").is_err() {
        assert!(from.elapsed().as_secs() < 20, "its name was never let go");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// The engine is asked to remove the volume and is not heard again: it may have, so nothing is claimed either way.
#[test]
fn a_volume_whose_removal_is_not_answered_is_not_said_to_be_there_or_gone() {
    let s = Scratch::new("unheard");
    let p = ContainerPlanner {
        says_within: std::time::Duration::from_millis(300),
        ..ContainerPlanner::clone(&planner(&s.0, DB))
    };
    let _fake = start(
        &s.0,
        &[
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            always("volume.list", &volumes(&[data(&[OURS])])),
            always("container.stop", &done()),
            always("container.remove", &done()),
            json!({"on": "volume.remove", "frames": []}).to_string(),
        ],
    );
    let owed = crate::reset_note::Owed::default();
    let not = p.reset(&owed, true, &mut |_| Ok(())).unwrap_err();
    assert!(not.begun);
    let said = "it is not known whether the volume shop-db-data was removed: ";
    assert!(not.why.starts_with(said), "{}", not.why);
}

/// The engine says the volume went and lists it still: not gone, whatever it said.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_volume_still_there_after_its_removal_is_never_said_to_be_gone() {
    let s = Scratch::new("still");
    let (d, _e, _p) = daemon(&s.0, DB);
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[data(&[])]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(
        !r.ok && r.error.contains("still has the volume shop-db-data"),
        "{}",
        r.error
    );
}

/// The question's answer is the deed: `resetplan` changes nothing and names what `reset` then deletes and leaves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_plan_names_what_the_reset_then_does() {
    let s = Scratch::new("plan");
    let src = DB.replace(
        "port  = 5432",
        "port  = 5432\n  mount {\n source = \"./seed\"\n path = \"/seed\"\n read_only = true\n }",
    );
    let (d, e, _p) = daemon(&s.0, &src);
    ran(&e, "migrate");
    let fake = start(
        &s.0,
        &[
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            always("volume.list", &volumes(&[data(&[OURS])])),
        ],
    );
    let planned = crate::reset_plan::answer(&d, "db").await.reset.unwrap();
    assert!(
        fake.ops()
            .iter()
            .all(|o| o == "container.inspect" || o == "volume.list"),
        "a question changed something: {:?}",
        fake.ops()
    );
    drop(fake);
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(r.reset.as_ref(), Some(&planned));
    let seed = s.0.join("shop/seed");
    assert_eq!(
        planned.words().done(None),
        format!(
            "reset — deleted container shop-db, volume shop-db-data; left folder {} (a folder of this machine); the next wake starts it empty, and migrate runs again when it is next needed",
            seed.display()
        )
    );
}

/// Something db writes to is left (a folder it mounts to write in), so its old data may be there still: it is not said
/// to start empty, and the tasks do not run again by themselves, which over old data could fail or do harm. The
/// command that runs them is named, in the question and after.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_that_leaves_what_the_block_writes_to_runs_no_task_again() {
    let s = Scratch::new("writable");
    let src = DB.replace(
        "port  = 5432",
        "port  = 5432\n  mount {\n source = \"./more\"\n path = \"/more\"\n }",
    );
    let (d, e, _p) = daemon(&s.0, &src);
    ran(&e, "migrate");
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let planned = crate::reset_plan::answer(&d, "db").await.reset.unwrap();
    drop(_fake);
    let fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(removed(&fake), ["shop-db-data"]);
    assert_eq!(r.reset.as_ref(), Some(&planned));
    assert!(e.task_record("migrate").unwrap().stale.is_empty());
    let next = "the next wake starts it on what is left; its old data may be there, so migrate does not run again by itself: `doze task migrate` runs it";
    assert_eq!(planned.words().next_said(), next);
}

/// A reset that failed left db off; the one that then succeeds puts it back as it was before the first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_reset_puts_the_instance_back_as_it_was_before_the_first() {
    for was_off in [false, true] {
        let s = Scratch::new("back");
        let (d, e, _p) = daemon(&s.0, DB);
        e.set_off("db", was_off).await.unwrap();
        let fake = failing(&s.0, 1);
        for _ in 0..2 {
            let r = admin::reset(&d, "db", listed()).await;
            assert!(!r.ok && e.get("db").unwrap().off);
            assert!(!r.error.contains("doze on"), "{}", r.error);
        }
        drop(fake);
        let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
        let r = admin::reset(&d, "db", listed()).await;
        assert!(r.ok, "{}", r.error);
        assert_eq!(e.get("db").unwrap().off, was_off);
    }
}

/// With no daemon to ask, the plan is made from doze.hcl, the engine and the record of what ran: the same as the
/// daemon's, and a refusal when no engine answers.
#[test]
fn the_plan_made_with_doze_stopped_says_the_same() {
    let s = Scratch::new("off");
    let home = s.0.join("home");
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), home.to_string_lossy().into_owned())]);
    let src = format!("{DB}{TASKS}");
    let path = s.0.join("doze.hcl").to_string_lossy().into_owned();
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(&src, &path, o, false)
    })
    .unwrap();
    let mut a = doze_engine::applied::Applied::default();
    for t in ["migrate", "lint", "seed", "views"] {
        a.tasks.insert(t.into(), TaskRecord::default());
    }
    a.save(Path::new(&cfg.state_file())).unwrap();
    let i = cfg.instance("db").unwrap();
    let socket = ContainerPlanner::new(&cfg, i, "doze".into())
        .unwrap()
        .socket;
    let refused = || crate::reset_plan::declared(&cfg, "db").unwrap().refused;
    assert!(
        refused().contains("no containers engine answers"),
        "{}",
        refused()
    );
    let good = std::fs::read(cfg.state_file()).unwrap();
    std::fs::write(cfg.state_file(), "{").unwrap();
    assert!(refused().contains("mend it"), "{}", refused());
    std::fs::write(cfg.state_file(), good).unwrap();
    let lines = [
        HELLO.to_owned(),
        always("container.inspect", &made(OURS, "shop-db", &ours())),
        always("volume.list", &volumes(&[data(&[OURS])])),
    ];
    let _fake = FakeEngine::start(socket.parent().unwrap(), &lines.join("\n")).unwrap();
    let v = crate::reset_plan::declared(&cfg, "db").unwrap();
    assert_eq!(
        v.words().deletes_said(None),
        "container shop-db, volume shop-db-data"
    );
    // A task turned off is one that ran against the data all the same.
    assert_eq!(v.again, ["migrate", "seed", "views"]);
}

/// The tasks of doze.hcl: `seed` is disabled, and `views` needs it.
const TASKS: &str = r#"
task "migrate" {
  run   = "true"
  after = [container.db]
}
task "lint" {
  run = "true"
}
task "seed" {
  run     = "true"
  enabled = false
  after   = [task.migrate]
}
task "views" {
  run   = "true"
  after = [task.seed]
}
"#;

/// The engine made from the same doze.hcl, disabled tasks and all, says what the plan with doze stopped says, and marks
/// each: a disabled task's record outlives it, so it runs on the empty database once it is enabled again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_daemon_and_a_plan_without_one_run_the_same_tasks_again() {
    let s = Scratch::new("same");
    let path = s.0.join("doze.hcl").to_string_lossy().into_owned();
    let home = s.0.join("home").to_string_lossy().into_owned();
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), home)]);
    let read = |tasks: &str| {
        crate::entry::with_options("0.0.0", &doze_config::NoModules, env.clone(), |o| {
            doze_config::parse(&format!("{DB}{tasks}"), &path, o, false)
        })
        .unwrap()
    };
    let cfg = read(TASKS);
    let p = planner(&s.0, DB);
    let engine = |cfg: &doze_config::Config| {
        let wiring = doze_config::stack::Wiring {
            planner: &|_| p.clone(),
            extra_env: BTreeMap::new(),
            fetch: None,
            outside: &|_| None,
        };
        Engine::new(doze_config::stack::to_stack(cfg, &wiring)).unwrap()
    };
    let e = engine(&cfg);
    for t in ["migrate", "lint", "seed", "views"] {
        ran(&e, t);
    }
    let sock = s.0.join("admin.sock");
    let d = Daemon::at(e.clone(), BTreeMap::new(), StackInfo::default(), sock)
        .with_containers(crate::container::Containers::new(vec![p.clone()]));
    let socket = ContainerPlanner::new(&cfg, cfg.instance("db").unwrap(), "doze".into())
        .unwrap()
        .socket;
    let lines = [
        HELLO.to_owned(),
        always("container.inspect", &made(OURS, "shop-db", &ours())),
        always("volume.list", &volumes(&[data(&[OURS])])),
    ];
    let offline = {
        let _fake = FakeEngine::start(socket.parent().unwrap(), &lines.join("\n")).unwrap();
        crate::reset_plan::declared(&cfg, "db").unwrap()
    };
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    let did = r.reset.unwrap();
    assert_eq!(did.again, ["migrate", "seed", "views"]);
    assert_eq!(did.again, offline.again);
    let stale = |t: &str| e.task_record(t).unwrap().stale;
    assert_eq!(
        ["migrate", "seed", "views"].map(stale),
        ["db's data is new"; 3]
    );
    assert_eq!(stale("lint"), "");

    // Enabled again, in the daemon of another day: it runs when something needs it.
    let e = engine(&read(&TASKS.replace("enabled = false", "enabled = true")));
    let (needed, last) = (doze_engine::tasks::Ask::Needed, e.task_record("seed"));
    let why = doze_engine::tasks::why_run(needed, false, false, "", last.as_ref(), None);
    assert_eq!(why.as_deref(), Some("db's data is new"));
}
