#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use super::*;
use doze_backup::manifest::{Block, FORMAT, Manifest, Part};
use doze_backup::note::{self, Note};
use doze_backup::written::Written;
use doze_backup::{Engine as Containers, Place, Spot};
use doze_engine::tasks::TaskSpec;
use doze_engine::{Engine, ProcessSpec, Service};
use std::path::PathBuf;
use std::time::Duration;

const WHO: &str = "doze backup, pid 7";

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

/// What a daemon does with the notes at its start, and says.
async fn starts(e: &Engine) -> Vec<String> {
    let mut said = Vec::new();
    crate::restores::at_start(e, &[], crate::resets_owed::START, &mut |l| said.push(l)).await;
    said
}

/// The note of a restore of `block`, whose data is in `at`, that is under way for as long as it is there.
fn under_way(e: &Engine, project: &str, block: &str) -> note::Held {
    let home = e.stack().home.clone();
    let note = Note {
        project: home.join(project),
        spots: vec![Spot {
            block: block.into(),
            part: "data".into(),
            place: Place::Folder(e.stack().cluster_dir(block)),
        }],
        ..Note::default()
    };
    note::Held::begin(&home, "9", note).unwrap()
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

    let held = Held::take(&d, &names(&["db"]), false, (WHO, ""))
        .await
        .unwrap();
    assert_eq!(held.awake, ["web", "db"], "its user first");
    for n in ["web", "db"] {
        assert!(!e.get(n).unwrap().state.running(), "{n}");
        assert!(e.wake(n, Cause::Command).await.is_err(), "{n} woke");
    }
    let second = Held::take(&d, &names(&["db"]), true, (WHO, "")).await;
    assert!(second.is_err_and(|why| why.contains("is being backed up by doze backup, pid 7")));
    assert_eq!(d.kept_off().by("web"), WHO);
    let no = crate::unary::wake(&d, "web").await.unwrap_err().to_string();
    assert!(no.contains(WHO), "{no}");
    let back = held.put_back(&d).await;
    assert_eq!(d.kept_off().by("web"), "");
    assert_eq!(back.lines, ["db", "web"]);
    assert_eq!(back.result, "");
    assert!(e.get("web").unwrap().state.running() && !e.get("db").unwrap().off);

    // What was off, or asleep, is so after.
    e.set_off("web", true).await.unwrap();
    e.stop("db", Cause::Command).await.unwrap();
    let held = Held::take(&d, &names(&["db"]), false, (WHO, ""))
        .await
        .unwrap();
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
        kept: Some(kept),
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
    let held = Held::take(&d, &names(&["db"]), true, (WHO, ""))
        .await
        .unwrap();
    std::fs::write(data.join("rows"), "new, in half").unwrap();
    let back = held.put_back(&d).await;
    assert_eq!(back.result, "");
    assert_eq!(std::fs::read_to_string(data.join("rows")).unwrap(), "old");
    assert!(crate::admin::half_reset(&d, "db").is_none());
    half_done(&e.stack().home, &data);
    starts(&e).await;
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

/// Killed, a restore is gone before the daemon sees that its connection closed. Whoever wakes the block in between is not
/// told of a process that is gone, and gets the old data, whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wake_that_comes_before_the_end_of_a_killed_restore_is_seen_waits_for_it() {
    let (d, e, dir) = stack("killed");
    let data = e.stack().cluster_dir("db");
    let rows = || std::fs::read_to_string(data.join("rows")).unwrap();
    let mut restore = std::process::Command::new("/bin/sleep")
        .arg("600")
        .spawn()
        .unwrap();
    let who = format!("doze restore, pid {}", restore.id());
    let (w, mut says) = crate::outbox::Writer::new(1 << 20);
    let (theirs, ask) = (d.clone(), Request::hold(&names(&["db"]), true, &who));
    // The connection, which is open until the test ends it.
    let open = tokio::spawn(async move { hold(&theirs, &w, &ask).await });
    says.recv().await.unwrap();
    half_done(&e.stack().home, &data);
    let no = crate::unary::wake(&d, "db").await.unwrap_err().to_string();
    assert!(no.contains(&who), "it lives: {no}");
    assert_eq!(d.kept_off().left("db"), None);

    restore.kill().unwrap();
    restore.wait().unwrap();
    let theirs = d.clone();
    let mut wakes = tokio::spawn(async move { crate::unary::wake(&theirs, "db").await });
    let early = tokio::time::timeout(Duration::from_millis(300), &mut wakes).await;
    assert!(early.is_err(), "{early:?}");
    assert_eq!(rows(), "new, in half", "the hold is still there");
    let why = kept(&d, "db").unwrap();
    let says = format!("doze is {}", doze_backup::PUTTING_BACK);
    assert!(why.contains(&says) && !why.contains(&who), "{why}");
    let not = d.claim("db", "reset").err().unwrap();
    assert!(not.contains(&says) && !not.contains(&who), "{not}");
    let all = crate::view::snapshot(&e, &BTreeMap::new(), &[], &d.around());
    let v = all.iter().find(|v| v.name == "db").unwrap();
    assert_eq!(v.kept_asleep_while, doze_backup::PUTTING_BACK);
    assert_eq!(v.kept_asleep_by, who, "for an older reader");
    open.abort();
    let woke = tokio::time::timeout(Duration::from_secs(15), wakes).await;
    woke.unwrap().unwrap().unwrap();
    assert_eq!(rows(), "old");
    assert!(e.get("db").unwrap().state.running());
    e.stop("db", Cause::Command).await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Whoever follows the stack hears that doze puts the old data back as that begins, not once it is over.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn who_follows_the_stack_hears_that_a_holder_is_gone() {
    let (d, e, dir) = stack("hears");
    let mut backup = std::process::Command::new("/bin/sleep")
        .arg("600")
        .spawn()
        .unwrap();
    let who = format!("doze restore, pid {}", backup.id());
    let (w, mut says) = crate::outbox::Writer::new(1 << 20);
    let (theirs, ask) = (d.clone(), Request::hold(&names(&["db"]), true, &who));
    let open = tokio::spawn(async move { hold(&theirs, &w, &ask).await });
    says.recv().await.unwrap();
    // For as long as this is there, nothing is put back.
    let its = under_way(&e, "project", "db");
    let mut changes = e.changes();
    while tokio::time::timeout(Duration::from_millis(300), changes.changed())
        .await
        .is_ok()
    {}
    backup.kill().unwrap();
    backup.wait().unwrap();
    open.abort();
    let hears = tokio::time::timeout(Duration::from_secs(5), changes.changed()).await;
    hears.expect("nobody was told").unwrap();
    assert_eq!(d.kept_off().left("db"), Some(doze_backup::PUTTING_BACK));
    drop(its);
    let over = async {
        while !d.kept_off().by("db").is_empty() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), over)
        .await
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The daemon that starts, or another doze, puts the old data back: nobody holds the block here, and it is said all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn old_data_that_is_put_back_after_a_start_is_said_of_its_block() {
    let (d, e, dir) = stack("behind");
    let its = under_way(&e, "project", "db");
    let said = |name: &str| {
        let all = crate::view::snapshot(&e, &BTreeMap::new(), &[], &d.around());
        let v = all.into_iter().find(|v| v.name == name).unwrap();
        v.kept_asleep_while
    };
    assert_eq!(said("db"), "", "a restore is under way");
    let pid = std::process::id();
    let lock = e.stack().home.join(format!("restores/9-{pid}.lock"));
    std::fs::write(lock, format!("{pid} undo\n")).unwrap();
    assert_eq!(said("db"), doze_backup::PUTTING_BACK);
    assert_eq!(said("web"), "");
    let pace = crate::resets_owed::Pace {
        say_every: Duration::from_millis(50),
        within: Duration::from_millis(100),
    };
    crate::restores::at_start(&e, &[], pace, &mut |_| {}).await;
    let mut changes = e.changes();
    drop(its);
    let hears = tokio::time::timeout(Duration::from_secs(5), changes.changed()).await;
    hears.expect("nobody was told that it is over").unwrap();
    assert_eq!(said("db"), "");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_later_process_with_the_number_of_one_that_held_is_not_it() {
    let mine = format!("doze restore, pid {}", std::process::id());
    let mut who = Who::of(&mine);
    assert!(who.mark.is_some() && !who.gone());
    who.mark = Some("another".into());
    assert!(who.gone());
    // It says nothing to go by: it is taken to be there.
    assert!(!Who::of("somebody").gone());
}

/// The old data cannot be put back: its file is on a disk that is not there. The person gives it up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_is_a_way_out_of_a_restore_cut_short() {
    let (d, e, dir) = stack("reset");
    let (home, data) = (e.stack().home.clone(), e.stack().cluster_dir("db"));
    half_done(&home, &data);
    let (kept, away) = (home.join("kept.tar"), dir.join("elsewhere"));
    std::fs::rename(&kept, &away).unwrap();
    let view = crate::data::answer(&d, &names(&["db"])).await.data;
    let view = view.first().unwrap();
    assert!(view.refused.is_empty() && view.half_restored.contains("doze reset db"));
    let r = crate::admin::reset(&d, "db", None).await;
    assert!(r.ok && !data.exists(), "{}", r.error);
    assert_eq!(crate::admin::half_reset(&d, "db"), None);
    e.wake("db", Cause::Command).await.unwrap();
    // The disk is back: what was reset is not undone.
    std::fs::rename(&away, &kept).unwrap();
    starts(&e).await;
    assert!(!data.join("rows").exists());
    e.stop("db", Cause::Command).await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Refused, a reset leaves nothing that says that the data may go: the next start would delete what is there then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_that_a_restore_refuses_deletes_nothing_later() {
    let (d, e, dir) = stack("refused");
    let data = e.stack().cluster_dir("db");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("rows"), "old").unwrap();
    e.wake("db", Cause::Command).await.unwrap();
    let restoring = under_way(&e, "project", "db");
    let r = crate::admin::reset(&d, "db", None).await;
    let pid = format!("kill -9 {}", std::process::id());
    assert!(
        !r.ok && r.error.contains("nothing of db was removed"),
        "{}",
        r.error
    );
    assert!(r.error.contains(&pid), "{}", r.error);
    assert!(
        e.get("db").unwrap().state.running(),
        "it was stopped for nothing"
    );
    // The same when the restore begins once the reset is at work.
    let wipe = crate::wipe::Wipe {
        engine: &e,
        name: "db",
        container: None,
        agreed: &[],
        asked_now: true,
    };
    let not = wipe.run().unwrap_err();
    assert!(!not.begun && not.why.contains(&pid), "{}", not.why);
    let left = std::fs::read_dir(data.parent().unwrap()).unwrap().count();
    assert_eq!(left, 1, "the mark of the reset is left");
    drop(restoring);
    // And when it may begin, but the note it has to change cannot be written.
    std::fs::write(data.join("rows"), "restored").unwrap();
    let new = |e: std::io::Result<std::fs::DirEntry>| e.unwrap().path().with_extension("new");
    let note = std::fs::read_dir(e.stack().home.join("restores"))
        .unwrap()
        .map(new)
        .next()
        .unwrap();
    let both = Note {
        spots: ["db", "web"]
            .map(|b| Spot {
                block: b.into(),
                part: "data".into(),
                place: Place::Folder(e.stack().cluster_dir(b)),
            })
            .to_vec(),
        ..Note::default()
    };
    std::fs::write(
        note.with_extension("json"),
        serde_json::to_vec(&both).unwrap(),
    )
    .unwrap();
    std::fs::create_dir_all(note.join("x")).unwrap();
    let not = wipe.run().unwrap_err();
    assert!(!not.begun, "{}", not.why);
    assert_eq!(
        std::fs::read_dir(data.parent().unwrap()).unwrap().count(),
        1
    );
    assert_eq!(
        std::fs::read_to_string(data.join("rows")).unwrap(),
        "restored"
    );
    e.stop("db", Cause::Command).await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// The end of a hold waits for restores of what it held, and for no other: of this project's, or of another's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hold_ends_beside_a_restore_of_something_else() {
    let (d, e, dir) = stack("beside");
    e.wake("web", Cause::Command).await.unwrap();
    for project in ["project", "elsewhere"] {
        let other = under_way(&e, project, "other");
        let held = Held::take(&d, &names(&["db"]), false, (WHO, ""))
            .await
            .unwrap();
        let back = tokio::time::timeout(Duration::from_secs(10), held.put_back(&d));
        let back = back
            .await
            .expect("it waited for the restore of another block");
        assert_eq!((back.lines.len(), back.result.as_str()), (2, ""));
        drop(other);
        std::fs::remove_dir_all(e.stack().home.join("restores")).unwrap();
    }
    // One of what it held is waited for, and takes no place among what may block.
    let its = under_way(&e, "project", "db");
    let held = Held::take(&d, &names(&["db"]), false, (WHO, ""))
        .await
        .unwrap();
    let (theirs, waits) = (d.clone(), Duration::from_millis(1500));
    let mut back = tokio::spawn(async move { held.put_back(&theirs).await });
    assert!(tokio::time::timeout(waits, &mut back).await.is_err());
    let places = d.inner.heavy.available_permits();
    let mut most = places;
    for _ in 0..50 {
        most = most.max(d.inner.heavy.available_permits());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(most, 2, "it keeps a place while it waits");
    drop(its);
    let back = tokio::time::timeout(Duration::from_secs(20), back).await;
    assert!(
        back.unwrap()
            .unwrap()
            .result
            .contains("could not be put back")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Whoever starts a daemon gives up on one that says nothing for a while.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_that_waits_for_a_restore_says_so_all_the_while() {
    let (_, e, dir) = stack("waits");
    let its = under_way(&e, "project", "db");
    let pace = crate::resets_owed::Pace {
        say_every: Duration::from_millis(300),
        within: Duration::from_secs(1),
    };
    let mut said = Vec::new();
    crate::restores::at_start(&e, &[], pace, &mut |l| said.push(l)).await;
    let waits = said.iter().filter(|l| l.starts_with("still waiting"));
    assert!(waits.count() >= 2, "{said:?}");
    let who = format!(
        "the data of db is being replaced by a `doze restore`, pid {}",
        std::process::id()
    );
    assert!(said.iter().all(|l| l.contains(&who)), "{said:?}");
    assert!(
        said.last()
            .unwrap()
            .starts_with("the rest of the stack starts meanwhile")
    );
    drop(its);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moved_home_is_put_right_at_its_next_start() {
    let (_, e, dir) = stack("moves");
    half_done(&e.stack().home, &e.stack().cluster_dir("db"));
    let to = dir.with_extension("moved");
    let _ = std::fs::remove_dir_all(&to);
    std::fs::rename(&dir, &to).unwrap();
    let moved = Engine::builder("t", &to)
        .state_file(to.join("project/.doze/state.json"))
        .build()
        .unwrap();
    let data = moved.stack().cluster_dir("db");
    let barred = || crate::restores::barred(&to, &data, None);
    assert!(barred().is_some());
    starts(&moved).await;
    assert_eq!(std::fs::read_to_string(data.join("rows")).unwrap(), "old");
    assert_eq!(barred(), None);
    let _ = std::fs::remove_dir_all(&to);
}

/// The note is all there is of which tasks ran on the new data, so it stays until that is recorded.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_record_that_cannot_be_written_is_said_and_kept_for_later() {
    let (d, e, dir) = stack("unheard");
    let home = e.stack().home.clone();
    let note = Note {
        project: dir.join("project"),
        ..Note::default()
    };
    let mut held = note::Held::begin(&home, "3", note).unwrap();
    let tasks = BTreeMap::from([("migrate".to_owned(), serde_json::Value::Null)]);
    held.placed(tasks).unwrap();
    // A folder where the project's state should be.
    let state = e.stack().state_file.clone();
    let _ = std::fs::remove_file(&state);
    std::fs::create_dir_all(&state).unwrap();
    let r = crate::restores::restored(&d).await;
    assert!(!r.ok && r.error.contains("not written down"), "{}", r.error);
    assert_eq!(note::all(&home).len(), 1);
    std::fs::remove_dir(&state).unwrap();
    assert!(crate::restores::restored(&d).await.ok);
    assert!(note::all(&home).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(start_paused = true)]
async fn who_copies_and_says_nothing_is_not_waited_for() {
    let (there, mut speaks) = watch::channel(());
    let began = tokio::time::Instant::now();
    let speaking = async {
        for _ in 0..10 {
            tokio::time::sleep(Duration::from_secs(60)).await;
            there.send_replace(());
        }
        std::future::pending::<()>().await;
    };
    tokio::select! {
        () = silent(&mut speaks) => {}
        () = speaking => {}
    }
    assert_eq!(began.elapsed(), Duration::from_secs(600) + SILENT_FOR);
}

/// A container goes for as long as its volumes are replaced, and nothing makes it again meanwhile.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_container_that_is_held_goes_and_its_volumes_stay() {
    use crate::container::reset_tests as engine;
    let s = engine::Scratch::new("holds");
    let (d, e, _p) = engine::daemon(&s.0, engine::DB);
    let had = [engine::data(&[engine::OURS])];
    // Stopped in the engine: it ran, so its volume holds data.
    let mut there = engine::made(engine::OURS, "shop-db", &engine::ours());
    there["ok"]["container"]["phase"] = "exited".into();
    let fake = engine::start(
        &s.0,
        &[
            engine::always("container.inspect", &there),
            engine::always("volume.list", &engine::volumes(&had)),
            engine::always("container.remove", &engine::done()),
        ],
    );
    let db = names(&["db"]);
    let v = crate::data::answer(&d, &db).await.data;
    assert!(v[0].volumes[0].there && v[0].refused.is_empty(), "{v:?}");
    let held = Held::take(&d, &db, true, ("doze restore, pid 7", "")).await;
    let held = held.unwrap();
    assert!(fake.ops().iter().any(|o| o == "container.remove"));
    assert!(engine::removed(&fake).is_empty());
    assert!(e.wake("db", Cause::Command).await.is_err());
    let v = crate::data::answer(&d, &db).await.data;
    assert!(v[0].volumes[0].there, "its data is said to be gone");
    let back = held.put_back(&d).await;
    assert!(back.lines.is_empty() && back.result.is_empty(), "{back:?}");
    assert!(!e.get("db").unwrap().off);
    drop(fake);
}

/// Of a shared container the data is everybody's who uses it, and whoever asks for it meanwhile hears who has it.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_container_that_is_held_says_whose_it_is_and_who_holds_it() {
    use doze_control::Op;
    let s = crate::share::fake::daemon(&crate::share::fake::folder("holds")).await;
    for project in ["shop", "blog"] {
        s.told(Op::ShareReady, "db", project).await;
    }
    let db = names(&["db"]);
    let v = crate::data::answer(&s.d, &db).await.data;
    let by: Vec<&str> = v[0].used_by.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(by, ["shop", "blog"]);
    assert_eq!(v[0].sleeps, ["db"]);
    let held = Held::take(&s.d, &db, false, (WHO, "")).await.unwrap();
    assert!(!s.running("db"));
    assert_eq!(s.view("db").await.kept_asleep_by, WHO);
    let no = s.call(Op::ShareReady, s.ask("db", "shop")).await;
    assert!(!no.ok && no.error.contains(WHO), "{}", no.error);
    let back = held.put_back(&s.d).await;
    assert_eq!((back.lines, back.result.as_str()), (db, ""));
    assert!(s.running("db"));
    s.told(Op::ShareReady, "db", "shop").await;
    s.end().await;
}

/// A project's daemon that makes room for another is not the one of the shared containers, and does not say so.
#[tokio::test]
async fn a_hold_that_comes_after_the_door_is_shut_hears_which_daemon_goes() {
    let (d, _e, dir) = stack("shut");
    d.inner.door.close();
    let (w, _says) = crate::outbox::Writer::new(1 << 20);
    let ask = Request::hold(&names(&["db"]), false, WHO);
    let no = hold(&d, &w, &ask).await.unwrap_err();
    assert_eq!(no, crate::share::leaving(&d));
    assert!(!no.contains("shared containers"), "{no}");
    let _ = std::fs::remove_dir_all(&dir);
}
