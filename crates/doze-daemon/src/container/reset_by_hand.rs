//! A reset of a real database in a real containers engine: rows written, reset, the database new, twice; the volume
//! something else made and the folder untouched; an unnamed volume another container mounts by name left with what is
//! in it, and a task run again; a reset whose daemon is killed half-way, finished by the next; a migration at work; another
//! project's folder that shares the container; a project copied, and moved, with a reset half done; and a set that changed since it was agreed to. Run by hand against a throwaway engine, never one in use:
//!
//! ```sh
//! doze-containersd --data $D/data --run $D/run --assets $SET --no-names --idle-exit-secs never &
//! cargo build -p doze-cli
//! DOZE_RESET_SOCKET=$D/run/engine.sock DOZE_RESET_DOZE=target/debug/doze \
//!   cargo test -p doze-daemon reset_by_hand -- --ignored --nocapture
//! ```
#![allow(clippy::unwrap_used, clippy::panic, clippy::print_stdout)]

use super::ContainerPlanner;
use super::engine::{all_volumes, connect, inspect};
use super::request::{BLOCK_LABEL, STACK_LABEL};
use crate::{Daemon, StackInfo, admin, resets_owed};
use doze_containers_proto::control::Op;
use doze_containers_proto::control::{Answer, Create, Sleep};
use doze_engine::tasks::TaskSpec;
use doze_engine::{Cause, Engine, Service};
use doze_runspec::{ContainerRequest, Mount};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const SRC: &str = r#"
stack = "resetproof"
container "db" {
  image         = "postgres:17"
  port          = 5432
  env           = { POSTGRES_HOST_AUTH_METHOD = "trust" }
  ready         = log("listening on IPv4 address")
  ready_timeout = "120s"
  volume "data" { path = "/var/lib/postgresql/data" }
  volume "extra" { path = "/extra" }
  mount {
    source = "./seed"
    path   = "/seed"
  }
}
"#;

/// Its data is in the unnamed volume of the image's own `VOLUME`.
const UNNAMED: &str = r#"
stack = "resetproof"
container "db" {
  image         = "postgres:17"
  port          = 5432
  env           = { POSTGRES_HOST_AUTH_METHOD = "trust" }
  ready         = log("listening on IPv4 address")
  ready_timeout = "120s"
}
"#;

/// doze's home of the project in `dir`: beside it, as it is never inside.
fn home_of(dir: &Path) -> PathBuf {
    let name = dir.file_name().unwrap().to_string_lossy();
    dir.with_file_name(format!("{name}-home"))
}

fn planner(dir: &Path, src: &str) -> Arc<ContainerPlanner> {
    planner_of(dir, &home_of(dir), src)
}

fn planner_of(dir: &Path, home: &Path, src: &str) -> Arc<ContainerPlanner> {
    let home = home.to_string_lossy().into_owned();
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), home)]);
    let path = dir.join("doze.hcl").to_string_lossy().into_owned();
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(src, &path, o, false)
    })
    .unwrap();
    let i = cfg.instance("db").unwrap().clone();
    let doze = PathBuf::from(std::env::var("DOZE_RESET_DOZE").unwrap());
    Arc::new(ContainerPlanner {
        socket: std::env::var("DOZE_RESET_SOCKET").unwrap().into(),
        ..ContainerPlanner::new(&cfg, &i, doze.canonicalize().unwrap()).unwrap()
    })
}

/// Removes the project in `dir` and doze's home of it.
fn remove(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
    let _ = std::fs::remove_dir_all(home_of(dir));
}

/// What Postgres answers to `sql` once it takes connections, as text: its last line before that is a moment early.
fn query(at: &str, sql: &str) -> String {
    for _ in 0..100 {
        match ask(at, sql) {
            Ok(said) if !said.is_empty() && !said.contains("the database system is") => {
                return said;
            }
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    panic!("the database never took a query");
}

fn ask(at: &str, sql: &str) -> std::io::Result<String> {
    let mut c = std::net::TcpStream::connect(at)?;
    c.set_read_timeout(Some(Duration::from_secs(10)))?;
    let hello = b"\x00\x03\x00\x00user\0postgres\0\0";
    let len = |n: usize| u32::try_from(n + 4).unwrap().to_be_bytes();
    c.write_all(&[&len(hello.len())[..], hello].concat())?;
    let body = [sql.as_bytes(), b"\0"].concat();
    c.write_all(&[b"Q", &len(body.len())[..], &body].concat())?;
    // Terminate: the server closes when it has answered, which ends the read.
    c.write_all(&[b"X", &len(0)[..]].concat())?;
    let mut out = Vec::new();
    c.read_to_end(&mut out)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

async fn wake(e: &Engine, sql: &'static str) -> String {
    let at = e.wake("db", Cause::Connection).await.unwrap().backend;
    tokio::task::spawn_blocking(move || query(&at, sql))
        .await
        .unwrap()
}

fn names(p: &ContainerPlanner) -> Vec<String> {
    let mut c = connect(&p.socket).unwrap();
    all_volumes(&mut c)
        .unwrap()
        .into_iter()
        .map(|v| v.name)
        .collect()
}

/// A reset as a person asks for it: the plan, and a yes to it.
async fn yes(d: &Daemon) -> doze_control::Response {
    let plan = crate::reset_plan::answer(d, "db").await.reset.unwrap();
    admin::reset(d, "db", Some(plan.words().agreed())).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine: see the comment"]
async fn a_real_database_is_new_after_its_reset() {
    let dir = std::env::temp_dir().join(format!("dzrr-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("seed")).unwrap();
    std::fs::write(dir.join("seed/keep"), "kept").unwrap();
    let p = planner(&dir, SRC);
    // Made by something else, before doze: the block names it and mounts it.
    connect(&p.socket)
        .unwrap()
        .call(Op::VolumeCreate {
            name: "resetproof-db-extra".into(),
            labels: BTreeMap::new(),
        })
        .unwrap();
    let e = Engine::builder("resetproof", p.home.join("projects/it"))
        .home(&p.home)
        .state_file(p.dir.join(".doze/state.json"))
        .service(Service::planned("db", p.clone()))
        .build()
        .unwrap();
    let info = StackInfo::default();
    let d = Daemon::at(e.clone(), BTreeMap::new(), info, dir.join("admin.sock"))
        .with_containers(vec![p.clone()]);
    for round in 0..2 {
        let made = wake(
            &e,
            "create table mark(id int); insert into mark values (42);",
        )
        .await;
        assert!(made.contains("INSERT 0 1"), "round {round}: {made:?}");
        let r = yes(&d).await;
        println!("round {round}: {} {:?}", r.error, r.reset);
        assert!(r.ok, "{}", r.error);
        println!("db {}", r.reset.unwrap().words().done(None));
        let left = names(&p);
        assert!(!left.contains(&"resetproof-db-data".to_owned()), "{left:?}");
        assert!(left.contains(&"resetproof-db-extra".to_owned()), "{left:?}");
        let asked = wake(&e, "select id from mark;").await;
        assert!(
            asked.contains("does not exist"),
            "round {round}: the old rows are back: {asked:?}"
        );
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("seed/keep")).unwrap(),
        "kept"
    );
    e.shutdown().await;
    remove(&dir);
}

/// The one unnamed volume db's container has.
fn unnamed(p: &ContainerPlanner) -> String {
    let mut c = connect(&p.socket).unwrap();
    let all = all_volumes(&mut c).unwrap();
    let mut its = all.into_iter().filter(|v| v.anonymous);
    let one = its.next().unwrap().name;
    assert_eq!(its.next(), None);
    one
}

/// What a container called `old` is while db is reset under it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Other {
    Running,
    Stopped,
    Asleep,
}

/// Makes `old`, which mounts `volume` by name, and brings it to `state`.
fn mount_by_name(p: &ContainerPlanner, volume: &str, state: Other) {
    let mut c = connect(&p.socket).unwrap();
    let request = ContainerRequest {
        entrypoint: Some(vec!["sleep".into()]),
        command: Some(vec!["600".into()]),
        mounts: vec![Mount::Volume {
            name: Some(volume.into()),
            target: "/old".into(),
            read_only: false,
            nocopy: false,
            subpath: None,
        }],
        ..ContainerRequest::default()
    };
    c.call(Op::ContainerCreate(Box::new(Create {
        name: Some("old".into()),
        image: "postgres:17".into(),
        request,
        sleep: Sleep::Never,
        stack: None,
        auto_remove: false,
    })))
    .unwrap();
    let container = "old".to_owned();
    if state != Other::Stopped {
        c.call(Op::ContainerStart {
            container: container.clone(),
        })
        .unwrap();
    }
    if state == Other::Asleep {
        c.call(Op::ContainerSleep { container }).unwrap();
    }
}

/// `old` still reads the database's files in the volume; it, and its own unnamed volume, are then removed.
fn still_reads(p: &ContainerPlanner) -> bool {
    let mut c = connect(&p.socket).unwrap();
    let container = "old".to_owned();
    let _ = c.call(Op::ContainerStart {
        container: container.clone(),
    });
    let read = c.call(Op::ContainerRead {
        container: container.clone(),
        path: "/old/PG_VERSION".into(),
        offset: 0,
        length: 16,
        wake: true,
    });
    c.call(Op::ContainerRemove {
        container,
        force: true,
        volumes: true,
    })
    .unwrap();
    matches!(read, Ok(Answer::Chunk(_)))
}

/// The engine removes a container's unnamed volumes by who made them, so one another container mounts by name has to
/// survive because the reset never asks for that. With nobody else on it, it goes, and the task runs again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine: see the comment"]
async fn an_unnamed_volume_another_container_mounts_by_name_is_left_with_its_data() {
    let dir = std::env::temp_dir().join(format!("dzru-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = planner(&dir, UNNAMED);
    let ran = dir.join("ran");
    let count = TaskSpec::new(["/bin/sh", "-c", "echo ran >> ran"], &dir);
    let e = Engine::builder("resetproof", p.home.join("projects/it"))
        .home(&p.home)
        .state_file(p.dir.join(".doze/state.json"))
        .service(Service::planned("db", p.clone()))
        .service(Service::task("migrate", count).needs("db"))
        .build()
        .unwrap();
    let info = StackInfo::default();
    let d = Daemon::at(e.clone(), BTreeMap::new(), info, dir.join("admin.sock"))
        .with_containers(vec![p.clone()]);
    let times = || std::fs::read_to_string(&ran).unwrap().lines().count();
    let states = [
        Some(Other::Running),
        Some(Other::Stopped),
        Some(Other::Asleep),
        None,
    ];
    for (round, state) in states.into_iter().enumerate() {
        wake(&e, "create table mark(id int);").await;
        for _ in 0..2 {
            e.wake("migrate", Cause::Connection).await.unwrap();
        }
        assert_eq!(times(), round + 1, "{state:?}");
        let volume = unnamed(&p);
        if let Some(state) = state {
            mount_by_name(&p, &volume, state);
        }
        let r = yes(&d).await;
        assert!(r.ok, "{state:?}: {}", r.error);
        println!("{state:?}: db {}", r.reset.unwrap().words().done(None));
        assert_eq!(names(&p).contains(&volume), state.is_some(), "{state:?}");
        if state.is_some() {
            assert!(still_reads(&p), "{state:?}: the volume lost what was in it");
            // Nobody uses it now; the next round looks for one unnamed volume.
            let mut c = connect(&p.socket).unwrap();
            c.call(Op::VolumeRemove { name: volume }).unwrap();
        }
        let asked = wake(&e, "select id from mark;").await;
        assert!(asked.contains("does not exist"), "{state:?}: {asked:?}");
    }
    e.shutdown().await;
    remove(&dir);
}

/// One volume, one container, and a migration that takes its time while the file `slow` is there.
const PLAIN: &str = r#"
stack = "resetproof"
container "db" {
  image         = "postgres:17"
  port          = 5432
  env           = { POSTGRES_HOST_AUTH_METHOD = "trust" }
  ready         = log("listening on IPv4 address")
  ready_timeout = "120s"
  volume "data" { path = "/var/lib/postgresql/data" }
}
"#;

struct Stack {
    d: Daemon,
    e: Engine,
    p: Arc<ContainerPlanner>,
    dir: PathBuf,
}

/// The stack of `src` in `dir`, as a daemon that has just started has it.
fn stack(dir: &Path, src: &str) -> Stack {
    stack_of(dir, &home_of(dir), src)
}

/// The same under this doze's home.
fn stack_of(dir: &Path, home: &Path, src: &str) -> Stack {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("doze.hcl"), src).unwrap();
    let p = planner_of(dir, home, src);
    let line = "echo began >> ran; if [ -e slow ]; then sleep 60; fi; echo ended >> ran";
    let migrate = TaskSpec::new(["/bin/sh", "-c", line], dir);
    let e = Engine::builder("resetproof", p.home.join("projects/it"))
        .home(&p.home)
        .state_file(p.dir.join(".doze/state.json"))
        .service(Service::planned("db", p.clone()))
        .service(Service::task("migrate", migrate).needs("db"))
        .build()
        .unwrap();
    let sock = dir.join("admin.sock");
    let d = Daemon::at(e.clone(), BTreeMap::new(), StackInfo::default(), sock)
        .with_containers(vec![p.clone()]);
    let dir = dir.to_owned();
    Stack { d, e, p, dir }
}

impl Stack {
    fn ran(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.dir.join("ran")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    async fn plan(&self) -> doze_control::ResetView {
        let r = crate::reset_plan::answer(&self.d, "db").await;
        r.reset.unwrap()
    }

    async fn marked(&self) {
        let made = wake(
            &self.e,
            "create table mark(id int); insert into mark values (42);",
        )
        .await;
        assert!(made.contains("INSERT 0 1"), "{made:?}");
    }

    /// The row is there still: nothing was reset.
    async fn has_its_row(&self) {
        let row = wake(&self.e, "select id from mark;").await;
        assert!(row.contains("42"), "{row:?}");
    }

    async fn is_new(&self) {
        let asked = wake(&self.e, "select id from mark;").await;
        assert!(asked.contains("does not exist"), "old rows: {asked:?}");
    }
}

fn scratch(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("dzr{tag}-{}", std::process::id()))
}

/// Waits until `path` is there.
async fn there(path: &Path) {
    for _ in 0..6000 {
        if path.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("{} never came", path.display());
}

/// The daemon that `a_reset_whose_daemon_is_killed_is_finished_by_the_next` kills: it resets db, and is not alive to say
/// how it went.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "run by the test that kills it"]
async fn the_daemon_that_is_killed() {
    let Ok(dir) = std::env::var("DOZE_RESET_KILLED") else {
        return;
    };
    let s = stack(Path::new(&dir), PLAIN);
    let agreed = s.plan().await.words().agreed();
    let r = admin::reset(&s.d, "db", Some(agreed)).await;
    println!("not killed in time: {} {:?}", r.ok, r.error);
}

/// SIGKILL to a daemon at each of several moments of a reset: whatever it had done, nothing starts on what is left, the
/// next daemon finishes it and says so, and db is new.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine: see the comment"]
async fn a_reset_whose_daemon_is_killed_is_finished_by_the_next() {
    let dir = scratch("k");
    let mut cut = 0;
    // Milliseconds after the note is there; `None`: as soon as the engine has no such container.
    for after_ms in [Some(0), Some(10), Some(25), None, None] {
        let s = stack(&dir, PLAIN);
        s.marked().await;
        s.e.wake("migrate", Cause::Connection).await.unwrap();
        let ran = s.ran().len();
        // This daemon goes without a word, as a killed one does; the child is the one that resets.
        s.e.shutdown().await;
        let note = s.p.place.record(&s.p.want.container);
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["the_daemon_that_is_killed", "--ignored", "--nocapture"])
            .env("DOZE_RESET_KILLED", &dir)
            .spawn()
            .unwrap();
        there(&note).await;
        match after_ms {
            Some(ms) => tokio::time::sleep(Duration::from_millis(ms)).await,
            None => {
                let mut c = connect(&s.p.socket).unwrap();
                while inspect(&mut c, &s.p.want.container).unwrap().is_some() {}
            }
        }
        child.kill().unwrap();
        child.wait().unwrap();
        let half = note.is_file();
        cut += usize::from(half);
        let left = names(&s.p);
        println!("killed {after_ms:?} ms in: note {half}, volumes {left:?}");
        let s = stack(&dir, PLAIN);
        if half {
            let why = s.p.prepare().unwrap_err();
            assert!(why.contains("`doze reset db` finishes it"), "{why}");
        }
        let mut said = Vec::new();
        let all = std::slice::from_ref(&s.p);
        let still = resets_owed::finish(&s.e, all, resets_owed::START, &mut |l| said.push(l)).await;
        println!("{said:#?}");
        assert!(still.is_empty() && !note.exists());
        assert!(!names(&s.p).contains(&"resetproof-db-data".to_owned()));
        assert_eq!(said.len(), if half { 2 } else { 0 });
        s.is_new().await;
        s.e.wake("migrate", Cause::Connection).await.unwrap();
        assert_eq!(s.ran().len(), ran + 2, "migrate did not run again");
        s.e.shutdown().await;
        assert!(yes(&s.d).await.ok);
    }
    assert!(cut > 0, "every reset ended before the kill");
    remove(&dir);
}

/// Rows in db and `migrate` run, then a reset whose daemon is killed once the container went: the volume is there still.
async fn half_reset(dir: &Path) {
    for _ in 0..5 {
        let s = stack(dir, PLAIN);
        s.marked().await;
        s.e.wake("migrate", Cause::Connection).await.unwrap();
        s.e.shutdown().await;
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["the_daemon_that_is_killed", "--ignored", "--nocapture"])
            .env("DOZE_RESET_KILLED", dir)
            .spawn()
            .unwrap();
        there(&s.p.place.record(&s.p.want.container)).await;
        child.kill().unwrap();
        child.wait().unwrap();
        if s.p.half_reset().is_some() && names(&s.p).contains(&"resetproof-db-data".to_owned()) {
            return;
        }
        yes(&s.d).await;
    }
    panic!("no reset was cut short with its volume there");
}

async fn finished(s: &Stack) -> Vec<String> {
    let mut said = Vec::new();
    let all = std::slice::from_ref(&s.p);
    let left = resets_owed::finish(&s.e, all, resets_owed::START, &mut |l| said.push(l)).await;
    assert!(left.is_empty());
    println!("{said:#?}");
    said
}

/// The password is changed, and the reset that the warning advises is run: the volume and the note of what it was filled
/// with are both new, nothing is warned of any more, and the new password is the one that counts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine: see the comment"]
async fn after_a_reset_the_volume_is_filled_with_the_new_password() {
    use super::first_start::changed;
    let dir = scratch("f");
    let with = |password: &str| {
        let env = format!("POSTGRES_PASSWORD = \"{password}\"");
        PLAIN.replace("POSTGRES_HOST_AUTH_METHOD = \"trust\"", &env)
    };
    let cfg = |src: &str| {
        let env = [("DOZE_HOME", home_of(&dir))];
        let env = env.map(|(k, v)| (k.to_owned(), v.to_string_lossy().into_owned()));
        let path = dir.join("doze.hcl").to_string_lossy().into_owned();
        crate::entry::with_options("0.0.0", &doze_config::NoModules, env.into(), |o| {
            doze_config::parse(src, &path, o, false)
        })
        .unwrap()
    };
    // `changed` asks the engine at the home's own socket.
    let run = super::engine::socket(&home_of(&dir));
    std::fs::create_dir_all(run.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(std::env::var("DOZE_RESET_SOCKET").unwrap(), &run).unwrap();
    let warned = |src: &str| {
        changed(
            &cfg(src),
            "db",
            "/var/lib/postgresql/data",
            &["POSTGRES_PASSWORD"],
        )
    };
    let id = || super::engine::volume_id(&run, "resetproof-db-data").unwrap();
    let ready = |s: Stack| async move {
        s.e.wake("db", Cause::Connection).await.unwrap();
        tokio::time::sleep(Duration::from_secs(4)).await;
        s.e.shutdown().await;
        s
    };
    let (old, new) = (with("one"), with("two"));
    ready(stack(&dir, &old)).await;
    let first = id();
    assert!(warned(&old).is_empty());
    assert_eq!(warned(&new), ["POSTGRES_PASSWORD"]);
    let s = stack(&dir, &new);
    let plan = s.plan().await;
    assert!(plan.deletes.iter().all(|i| i.what != "folder"), "{plan:?}");
    assert!(yes(&s.d).await.ok);
    ready(s).await;
    assert_ne!(id(), first);
    assert!(warned(&new).is_empty(), "still warned after the reset");
    assert_eq!(warned(&old), ["POSTGRES_PASSWORD"], "nothing was noted");
    assert!(yes(&stack(&dir, &new).d).await.ok);
    remove(&dir);
}

/// One folder, two branches with a stack name each, and rows in both databases. The reset of the first is cut short; on
/// the second it is finished, and that one's rows are there; back on the first db is new.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine: see the comment"]
async fn a_branch_with_its_own_stack_name_keeps_its_rows() {
    let dir = scratch("b");
    let next = PLAIN.replace("\"resetproof\"", "\"resetnext\"");
    let n = stack(&dir, &next);
    n.marked().await;
    n.e.shutdown().await;
    half_reset(&dir).await;
    let n = stack(&dir, &next);
    assert_eq!(n.p.half_reset(), None);
    let said = finished(&n).await;
    assert!(said[1].contains("deleted"), "{said:?}");
    assert!(!said[1].contains("resetnext-db"), "{said:?}");
    let left = names(&n.p);
    assert!(!left.contains(&"resetproof-db-data".to_owned()), "{left:?}");
    n.has_its_row().await;
    n.e.shutdown().await;
    let s = stack(&dir, PLAIN);
    s.is_new().await;
    s.e.shutdown().await;
    assert!(yes(&s.d).await.ok);
    let n = stack(&dir, &next);
    assert!(yes(&n.d).await.ok);
    remove(&dir);
}

/// A project is copied, and then moved, with a reset of its database half done. The copy deletes nothing and starts
/// nothing, also once the project that asked has finished: the container is that one's. The moved one finishes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine: see the comment"]
async fn a_copied_and_a_moved_project_with_a_reset_half_done() {
    let dir = scratch("t");
    let (a, home) = (dir.join("a"), home_of(&dir.join("a")));
    half_reset(&a).await;
    let copy = dir.join("copy");
    let done = std::process::Command::new("cp")
        .arg("-R")
        .args([&a, &copy])
        .status();
    assert!(done.unwrap().success());
    let c = stack_of(&copy, &home, PLAIN);
    let had = names(&c.p);
    let said = finished(&c).await;
    assert!(
        said.len() == 1 && said[0].contains(&*a.to_string_lossy()),
        "{said:?}"
    );
    assert!(c.e.wake("db", Cause::Connection).await.is_err());
    assert!(c.e.wake("migrate", Cause::Connection).await.is_err());
    assert_eq!(names(&c.p), had, "the copy deleted something");
    let s = stack(&a, PLAIN);
    assert!(finished(&s).await[1].starts_with("finished"));
    s.is_new().await;
    s.marked().await;
    // A connection does not try one that was just refused again at once.
    tokio::time::sleep(Duration::from_secs(6)).await;
    let why = c.e.wake("db", Cause::Connection).await.unwrap_err();
    assert!(why.to_string().contains("the same stack name"), "{why}");
    c.e.shutdown().await;
    s.has_its_row().await;
    // Empty again for the second half, which writes the row itself.
    assert!(yes(&s.d).await.ok);
    s.e.shutdown().await;
    std::fs::remove_dir_all(&copy).unwrap();

    half_reset(&a).await;
    let moved = dir.join("moved");
    std::fs::rename(&a, &moved).unwrap();
    let m = stack_of(&moved, &home, PLAIN);
    let ran = m.ran().len();
    assert!(finished(&m).await[1].starts_with("finished"));
    m.is_new().await;
    m.e.wake("migrate", Cause::Connection).await.unwrap();
    assert_eq!(m.ran().len(), ran + 2, "migrate did not run again");
    m.e.shutdown().await;
    assert!(yes(&m.d).await.ok);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine: see the comment"]
async fn a_migration_at_work_is_stopped_and_runs_again() {
    let dir = scratch("m");
    let s = stack(&dir, PLAIN);
    s.marked().await;
    std::fs::write(dir.join("slow"), "").unwrap();
    let at_work = {
        let e = s.e.clone();
        tokio::spawn(async move { e.wake("migrate", Cause::Connection).await })
    };
    there(&dir.join("ran")).await;
    let agreed = s.plan().await.words().agreed();
    let r = admin::reset(&s.d, "db", Some(agreed)).await;
    assert!(r.ok, "{}", r.error);
    println!("db {}", r.reset.as_ref().unwrap().words().done(None));
    assert_eq!(r.reset.unwrap().again, ["migrate"]);
    println!("the run under way: {:?}", at_work.await.unwrap());
    assert_eq!(s.ran(), ["began"], "it was left to end");
    std::fs::remove_file(dir.join("slow")).unwrap();
    s.is_new().await;
    s.e.wake("migrate", Cause::Connection).await.unwrap();
    assert_eq!(s.ran(), ["began", "began", "ended"]);
    s.e.shutdown().await;
    assert!(yes(&s.d).await.ok);
    remove(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine: see the comment"]
async fn another_folder_that_shares_the_container_refuses_the_reset() {
    let dir = scratch("n");
    let s = stack(&dir.join("one"), PLAIN);
    s.marked().await;
    let other = dir.join("two/doze.hcl");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    std::fs::write(&other, PLAIN).unwrap();
    let ran_as = |name: &str| {
        doze_projects::update(&s.p.home.join("projects/two"), |r| {
            r.config = other.to_string_lossy().into_owned();
            r.name = name.into();
        })
        .unwrap();
    };
    ran_as("resetproof");
    // From before there were notes of whose a container is, and both have started db.
    std::fs::remove_file(s.p.home.join("held/resetproof-db.json")).unwrap();
    std::fs::create_dir_all(s.p.home.join("projects/two/clusters/db")).unwrap();
    let r = yes(&s.d).await;
    println!("{}", r.error);
    assert!(!r.ok && r.error.contains("two"), "{}", r.error);
    s.has_its_row().await;
    // The other gives itself a name of its own, and runs under it.
    std::fs::write(&other, PLAIN.replace("resetproof", "resettwo")).unwrap();
    let r = yes(&s.d).await;
    println!("{}", r.error);
    assert!(!r.ok, "its data is its own until it has run elsewhere");
    ran_as("resettwo");
    let r = yes(&s.d).await;
    assert!(r.ok, "{}", r.error);
    s.is_new().await;
    s.e.shutdown().await;
    assert!(yes(&s.d).await.ok);
    remove(&dir);
}

/// What would go has changed since the yes: once by a volume with the block's labels, once by doze making the container
/// again, whose image gives it an unnamed volume of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine: see the comment"]
async fn a_set_that_changed_since_it_was_agreed_to_is_asked_for_again() {
    let dir = scratch("c");
    let s = stack(&dir, PLAIN);
    s.marked().await;
    let agreed = s.plan().await.words().agreed();
    let labels = [(STACK_LABEL, "resetproof"), (BLOCK_LABEL, "db")]
        .map(|(k, v)| (k.to_owned(), v.to_owned()));
    let old = Op::VolumeCreate {
        name: "resetproof-db-old".into(),
        labels: BTreeMap::from(labels),
    };
    connect(&s.p.socket).unwrap().call(old).unwrap();
    let r = admin::reset(&s.d, "db", Some(agreed)).await;
    println!("{}", r.error);
    assert!(
        !r.ok && r.error.contains("resetproof-db-old"),
        "{}",
        r.error
    );
    s.has_its_row().await;
    let agreed = s.plan().await.words().agreed();
    let r = admin::reset(&s.d, "db", Some(agreed)).await;
    println!("db {}", r.reset.unwrap().words().done(None));
    let left = names(&s.p);
    let its = |n: &String| n == "resetproof-db-data" || n == "resetproof-db-old";
    assert!(!left.iter().any(its), "{left:?}");
    s.is_new().await;
    s.e.shutdown().await;
    assert!(yes(&s.d).await.ok);

    let s = stack(&dir, UNNAMED);
    s.marked().await;
    let agreed = s.plan().await.words().agreed();
    let first = unnamed(&s.p);
    s.e.shutdown().await;
    // The block changes, and the next daemon makes the container again.
    let s = stack(
        &dir,
        &UNNAMED.replace("\"trust\" }", "\"trust\", MORE = \"1\" }"),
    );
    s.is_new().await;
    let r = admin::reset(&s.d, "db", Some(agreed)).await;
    println!("{}", r.error);
    assert!(!r.ok && r.error.contains("unnamed volume"), "{}", r.error);
    let name = &s.p.want.container;
    let still = inspect(&mut connect(&s.p.socket).unwrap(), name).unwrap();
    assert!(still.is_some(), "the container went");
    let agreed = s.plan().await.words().agreed();
    assert!(
        agreed.contains(&first),
        "the first one is forgotten: {agreed:?}"
    );
    let r = admin::reset(&s.d, "db", Some(agreed.clone())).await;
    assert!(r.ok, "{}", r.error);
    println!("db {}", r.reset.unwrap().words().done(None));
    let left = names(&s.p);
    assert!(!agreed.iter().any(|n| left.contains(n)), "{left:?}");
    s.e.shutdown().await;
    remove(&dir);
}
