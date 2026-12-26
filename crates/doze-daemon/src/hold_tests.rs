#![allow(clippy::unwrap_used, clippy::panic)]

use super::*;
use doze_backup::manifest::{Block, FORMAT, Manifest, Part};
use doze_backup::note::{self, Note};
use doze_backup::written::Written;
use doze_backup::{Engine as Containers, Place, Spot};
use doze_engine::tasks::TaskSpec;
use doze_engine::{Engine, ProcessSpec, Service};
use std::path::PathBuf;
use std::time::Duration;

/// `web` uses `db`, and the task `migrate` works on it; both run a `sleep`.
fn stack(tag: &str) -> (Daemon, Engine, PathBuf) {
    let dir = std::env::temp_dir().join(format!("dzd-hold-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("project")).unwrap();
    let dir = std::fs::canonicalize(&dir).unwrap();
    let sleeps = || ProcessSpec::new(["/bin/sh", "-c", "exec sleep 600"], &dir);
    let e = Engine::builder("t", &dir)
        .state_file(dir.join("project/.doze/state.json"))
        .service(Service::process("db", sleeps()))
        .service(Service::process("web", sleeps()).needs("db"))
        .service(Service::task("migrate", TaskSpec::new(["true"], "true")).needs("db"))
        .build()
        .unwrap();
    let sock = dir.join("run/doze.admin.sock");
    let info = crate::StackInfo::default();
    let d = Daemon::at(e.clone(), BTreeMap::new(), info, sock);
    (d, e, dir)
}

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|n| (*n).to_owned()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_held_sleeps_with_its_users_until_it_is_let_go() {
    let (d, e, dir) = stack("held");
    e.wake("web", Cause::Command).await.unwrap();
    let data = crate::data::answer(&d, &names(&["db"])).await.data;
    let db = data.first().unwrap();
    assert_eq!((db.kind.as_str(), db.sleeps.len()), ("app", 2), "{db:?}");
    assert!(db.tasks.contains_key("migrate"));

    let held = Held::take(&d, &names(&["db"]), false).await.unwrap();
    assert_eq!(held.awake, ["web", "db"], "its user first");
    for n in ["web", "db"] {
        assert!(!e.get(n).unwrap().state.running(), "{n}");
        assert!(e.wake(n, Cause::Command).await.is_err(), "{n} woke");
    }
    let second = Held::take(&d, &names(&["db"]), true).await;
    assert!(second.is_err_and(|why| why.contains("is being backed up")));
    let back = held.put_back(&d).await;
    assert_eq!(back.lines, ["db", "web"]);
    assert_eq!(back.result, "");
    assert!(e.get("web").unwrap().state.running() && !e.get("db").unwrap().off);

    // What was off, or asleep, is so after.
    e.set_off("web", true).await.unwrap();
    e.stop("db", Cause::Command).await.unwrap();
    let held = Held::take(&d, &names(&["db"]), false).await.unwrap();
    assert!(held.awake.is_empty());
    assert!(held.put_back(&d).await.lines.is_empty());
    assert!(e.get("web").unwrap().off && !e.get("db").unwrap().off);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a restore of `db` that is killed leaves: the note, half of the new data, and the old data in a file.
fn half_done(home: &std::path::Path, data: &std::path::Path) {
    std::fs::create_dir_all(data).unwrap();
    std::fs::write(data.join("rows"), "old").unwrap();
    let kept = home.join("kept.tar");
    let spot = Spot {
        block: "db".into(),
        part: "data".into(),
        place: Place::Folder(data.to_owned()),
    };
    let mut block = Block {
        name: "db".into(),
        parts: vec![Part {
            name: "data".into(),
            ..Part::default()
        }],
        ..Block::default()
    };
    let mut to = Written::begin(&kept).unwrap();
    let (engine, spots) = (Containers::of(home), vec![spot]);
    doze_backup::copy::block(&engine, &mut to, &mut block, &spots, &|| false).unwrap();
    to.finish(&Manifest {
        format: FORMAT,
        blocks: vec![block],
        ..Manifest::default()
    })
    .unwrap();
    let note = Note {
        project: home.join("project"),
        kept,
        spots,
        ..Note::default()
    };
    drop(note::Held::begin(home, "1", note).unwrap());
    std::fs::write(data.join("rows"), "new, in half").unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restore_cut_short_is_undone_before_anything_starts() {
    let (d, e, dir) = stack("undone");
    let data = e.stack().cluster_dir("db");
    half_done(&e.stack().home, &data);
    let why = crate::admin::half_reset(&d, "db").unwrap();
    assert!(why.contains("doze restore --undo"), "{why}");
    assert!(crate::admin::half_reset(&d, "web").is_none());
    let woke = e.wake("db", Cause::Command).await;
    assert!(woke.is_err(), "it started on half of the new data");

    // When the hold of the one who was killed ends; the start of a daemon does the same.
    let held = Held::take(&d, &names(&["db"]), true).await.unwrap();
    std::fs::write(data.join("rows"), "new, in half").unwrap();
    let back = held.put_back(&d).await;
    assert_eq!(back.result, "");
    assert_eq!(std::fs::read_to_string(data.join("rows")).unwrap(), "old");
    assert!(crate::admin::half_reset(&d, "db").is_none());
    half_done(&e.stack().home, &data);
    crate::restores::at_start(&e, &[]).await;
    assert_eq!(std::fs::read_to_string(data.join("rows")).unwrap(), "old");
    e.wake("db", Cause::Command).await.unwrap();
    e.stop("db", Cause::Command).await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restore_in_place_says_which_tasks_ran() {
    let (d, e, dir) = stack("tasks");
    let rec = doze_engine::applied::TaskRecord {
        result: "done".into(),
        ..Default::default()
    };
    e.set_task_record("migrate", Some(rec.clone()));
    let placed = |tasks| {
        let note = Note {
            project: dir.join("project"),
            ..Note::default()
        };
        let mut held = note::Held::begin(&e.stack().home, "2", note).unwrap();
        held.placed(BTreeMap::from([("migrate".to_owned(), tasks)]))
            .unwrap();
    };
    placed(serde_json::Value::Null);
    assert!(crate::restores::restored(&d).await.ok);
    assert!(e.task_record("migrate").is_none(), "it runs again");
    placed(serde_json::to_value(&rec).unwrap());
    assert!(crate::restores::restored(&d).await.ok);
    assert_eq!(e.task_record("migrate").unwrap().result, "done");
    tokio::time::sleep(Duration::from_millis(1)).await;
    let _ = std::fs::remove_dir_all(&dir);
}
