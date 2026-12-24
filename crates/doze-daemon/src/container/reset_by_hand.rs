//! A reset of a real database in a real containers engine: rows written, reset, the database new, twice; the volume
//! something else made and the folder untouched; an unnamed volume another container mounts by name left with what is
//! in it, and a task run again. Run by hand against a throwaway engine, never one in use:
//!
//! ```sh
//! doze-containersd --data $D/data --run $D/run --assets $SET --no-names --idle-exit-secs never &
//! cargo build -p doze-cli
//! DOZE_RESET_SOCKET=$D/run/engine.sock DOZE_RESET_DOZE=target/debug/doze \
//!   cargo test -p doze-daemon reset_by_hand -- --ignored --nocapture
//! ```
#![allow(clippy::unwrap_used, clippy::panic, clippy::print_stdout)]

use super::ContainerPlanner;
use super::engine::{all_volumes, connect};
use crate::{Daemon, StackInfo, admin};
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

fn planner(dir: &Path, src: &str) -> Arc<ContainerPlanner> {
    let home = dir.join("home").to_string_lossy().into_owned();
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
    let e = Engine::builder("resetproof", dir.join(".doze"))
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
        let r = admin::reset(&d, "db", None).await;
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
    let _ = std::fs::remove_dir_all(&dir);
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
    let e = Engine::builder("resetproof", dir.join(".doze"))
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
        let r = admin::reset(&d, "db", None).await;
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
    let _ = std::fs::remove_dir_all(&dir);
}
