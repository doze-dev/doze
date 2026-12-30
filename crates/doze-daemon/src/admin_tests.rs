#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::reset_note::Owed;
use doze_engine::{Cause, Engine, ProcessSpec, Service};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

fn stack(tag: &str) -> (Daemon, Engine, PathBuf) {
    let dir = std::env::temp_dir().join(format!("dzd-admin-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let spec = ProcessSpec::new(["/bin/sh", "-c", "exec sleep 600"], &dir);
    let e = Engine::builder("t", &dir)
        .state_file(dir.join("project/.doze/state.json"))
        .service(Service::process("db", spec))
        .build()
        .unwrap();
    let sock = dir.join("run/doze.admin.sock");
    let d = Daemon::at(
        e.clone(),
        BTreeMap::new(),
        crate::StackInfo::default(),
        sock,
    );
    (d, e, dir)
}

/// Waits until `is`, on a machine with much to do for a long time; that it never came is said, not taken for granted.
async fn until(what: &str, is: impl Fn() -> bool) {
    let from = std::time::Instant::now();
    while !is() {
        assert!(
            from.elapsed() < Duration::from_secs(120),
            "{what} never came"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// The refusals before a person's word do not hold the next start back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_person_calls_good_is_tried_at_once() {
    let (_, _, dir) = stack("as-is");
    let e = Engine::builder("t", &dir)
        .state_file(dir.join("project/.doze/state.json"))
        .service(Service::process(
            "db",
            ProcessSpec::new(["/bin/sh", "-c", "exit 3"], &dir),
        ))
        .build()
        .unwrap();
    let sock = dir.join("run/doze.admin.sock");
    let d = Daemon::at(
        e.clone(),
        BTreeMap::new(),
        crate::StackInfo::default(),
        sock,
    );
    let woke = |e: Engine| async move {
        let woke = e.wake("db", Cause::Connection).await;
        woke.unwrap_err().to_string()
    };
    for _ in 0..3 {
        let _ = e.wake("db", Cause::Command).await;
    }
    assert!(woke(e.clone()).await.contains("the next try is in"));
    assert!(!is_good(&d, "db", Err("a full disk".into())).ok);
    assert!(woke(e.clone()).await.contains("the next try is in"));
    assert!(is_good(&d, "db", Ok(true)).ok);
    let why = woke(e).await;
    assert!(!why.contains("the next try is in"), "{why}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A reset waiting for its wipe refuses every wake of the instance (a pooled client reconnecting must not start the
/// engine on the folder about to be deleted), refuses a second reset of the same name, and leaves the instance in the
/// run, asleep and startable, once the data is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_keeps_the_instance_from_waking_until_its_data_is_gone() {
    let (d, e, dir) = stack("reset");
    let data = e.stack().cluster_dir("db");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("row"), "kept until reset").unwrap();
    e.wake("db", Cause::Command).await.unwrap();

    let held = d.inner.wipes.clone().lock_owned().await;
    let resetting = {
        let d = d.clone();
        tokio::spawn(async move { reset(&d, "db", None).await })
    };
    until("the reset", || e.get("db").is_some_and(|i| i.off)).await;
    let woke = e.wake("db", Cause::Command).await;
    assert!(
        matches!(woke, Err(doze_engine::Error::Off(_))),
        "a wake during a reset started the instance on the data being deleted: {woke:?}"
    );
    let second = reset(&d, "db", None).await;
    assert!(
        !second.ok && second.error.contains("try again"),
        "{second:?}"
    );
    assert!(data.join("row").exists(), "the wipe ran before its turn");

    drop(held);
    let done = resetting.await.unwrap();
    assert!(done.ok, "{done:?}");
    assert!(!data.exists(), "the data folder is still there");
    let after = e.get("db").unwrap();
    assert!(!after.off, "a reset left the instance turned off");
    assert!(!after.state.running());
    e.wake("db", Cause::Command).await.unwrap();
    e.stop("db", Cause::Command).await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Clients that connect all the while a reset runs: none of them ever has it started on the data that goes, and what
/// they start afterwards is not deleted. In which moment a wake comes is up to chance here; the test above holds the reset at one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_wake_starts_it_on_data_that_a_reset_deletes() {
    let dir = std::env::temp_dir().join(format!("dzd-admin-storm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let state = dir.join("project/.doze/state.json");
    // Each start says whether it found the old row, and leaves one of its own.
    let script = r#"d=$(cat data); if [ -e "$d/row" ]; then echo old >> starts; else echo new >> starts; fi
mkdir -p "$d"; echo mine > "$d/mine"; exec sleep 600"#;
    let e = Engine::builder("t", &dir)
        .state_file(state)
        .service(Service::process(
            "db",
            ProcessSpec::new(["/bin/sh", "-c", script], &dir),
        ))
        .build()
        .unwrap();
    let sock = dir.join("run/doze.admin.sock");
    let d = Daemon::at(
        e.clone(),
        BTreeMap::new(),
        crate::StackInfo::default(),
        sock,
    );
    let data = e.stack().cluster_dir("db");
    std::fs::write(dir.join("data"), data.to_str().unwrap()).unwrap();
    let starts = || std::fs::read_to_string(dir.join("starts")).unwrap_or_default();
    for round in 0..5 {
        e.stop("db", Cause::Command).await.unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("row"), "old").unwrap();
        let _ = std::fs::remove_file(dir.join("starts"));
        e.wake("db", Cause::Command).await.unwrap();
        until("its first start", || {
            !starts().is_empty() && data.join("mine").exists()
        })
        .await;
        let mut clients = tokio::task::JoinSet::new();
        for _ in 0..4 {
            let e = e.clone();
            clients.spawn(async move {
                loop {
                    let _ = e.wake("db", Cause::Connection).await;
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            });
        }
        let done = reset(&d, "db", None).await;
        assert!(done.ok, "round {round}: {done:?}");
        assert!(
            !data.join("row").exists(),
            "round {round}: the old row is there"
        );
        until("a start after the reset", || {
            starts().contains("new") && data.join("mine").exists()
        })
        .await;
        clients.shutdown().await;
        assert_eq!(
            starts().matches("old").count(),
            1,
            "round {round}: {}",
            starts()
        );
        assert!(
            data.join("mine").exists(),
            "round {round}: a new start's data went"
        );
    }
    e.stop("db", Cause::Command).await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// An instance that was off before its reset is still off after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_leaves_an_instance_that_was_off_turned_off() {
    let (d, e, dir) = stack("reset-off");
    e.set_off("db", true).await.unwrap();
    let done = reset(&d, "db", None).await;
    assert!(done.ok, "{done:?}");
    assert!(e.get("db").unwrap().off);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Work whose request is given up half-way (the client that asked hung up) goes on to its end with the instance
/// still off and its name still held: put back at once, the instance could be started on a folder that is still
/// being deleted. Once the work ends the instance is back in the run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn work_outlives_a_request_given_up_and_then_puts_the_instance_back() {
    let (d, e, dir) = stack("givenup");
    let (finish, wait) = mpsc::channel::<()>();
    let working = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (owned, w) = (d.clone(), std::sync::Arc::clone(&working));
    let rule = OffRule {
        was_off: off_now,
        back: |()| true,
    };
    let work = move |_| async move {
        // Real work on a blocking thread, as a wipe of a big folder is.
        let _ = owned
            .heavy(move || {
                w.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = wait.recv();
                w.store(false, std::sync::atomic::Ordering::SeqCst);
            })
            .await;
    };
    let request = while_kept_off(&d, "db", "reset", rule, async {}, work);
    assert!(
        tokio::time::timeout(Duration::from_millis(500), request)
            .await
            .is_err(),
        "the request was dropped"
    );
    assert!(working.load(std::sync::atomic::Ordering::SeqCst));
    // The work still runs: nothing may start the instance and nothing else may change it.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        e.get("db").is_some_and(|i| i.off),
        "put back under the work"
    );
    let second = d.claim("db", "reset").err().unwrap_or_default();
    assert!(second.contains("is being reset right now"), "{second}");
    finish.send(()).unwrap();
    let from = std::time::Instant::now();
    while e.get("db").is_some_and(|i| i.off) || d.claim("db", "reset").is_err() {
        assert!(
            from.elapsed() < Duration::from_secs(5),
            "the instance stayed turned off or held"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!working.load(std::sync::atomic::Ordering::SeqCst));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A reset asked for while the instance's data is being moved is refused, and the refusal says what holds it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_during_a_change_says_a_change_is_under_way() {
    let (d, e, dir) = stack("resetmig");
    let _changing = d.claim("db", "changed").unwrap();
    let r = reset(&d, "db", None).await;
    assert!(!r.ok);
    assert!(
        r.error.contains("is being changed right now") && r.error.contains("cannot be reset"),
        "{}",
        r.error
    );
    assert!(!e.get("db").is_some_and(|i| i.off));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A reset takes the note of an unfinished migrate with the data, so the instance starts empty with no file removed
/// by hand. What the migrate set aside (a folder beside the data) is not the daemon's to delete, and stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_takes_the_note_of_an_unfinished_migrate() {
    let (d, e, dir) = stack("resetnote");
    let data = e.stack().cluster_dir("db");
    let (note, aside) = (
        data.with_file_name("db.migrating"),
        data.with_file_name("db.pg16-1"),
    );
    std::fs::create_dir_all(data.join("base")).unwrap();
    std::fs::create_dir_all(&aside).unwrap();
    std::fs::write(&note, "x\n").unwrap();
    // Another instance's data, whose name only begins the same: untouched.
    let other = data.with_file_name("db.migrating.d");
    std::fs::create_dir_all(&other).unwrap();
    let r = reset(&d, "db", None).await;
    assert!(r.ok, "{}", r.error);
    assert!(!data.exists() && !note.exists());
    assert!(aside.is_dir() && other.is_dir());
    let _ = std::fs::remove_dir_all(&dir);
}

/// `doze on` and `doze off` are refused while the instance is being reset or changed: an on would put it back
/// into the run under the work, and an off would be undone when the work ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn on_and_off_are_refused_while_the_instance_is_worked_on() {
    let (d, e, dir) = stack("onoff");
    for doing in ["reset", "changed"] {
        let held = d.claim("db", doing).unwrap();
        e.set_off("db", true).await.unwrap();
        let on = crate::unary::off(&d, "db", false).await;
        let said = on.err().map(|err| err.to_string()).unwrap_or_default();
        assert!(
            said.contains(&format!("is being {doing} right now")),
            "{said}"
        );
        assert!(e.get("db").unwrap().off, "put back under the work");
        e.set_off("db", false).await.unwrap();
        let off = crate::unary::off(&d, "db", true).await;
        assert!(off.is_err(), "an off was taken that the work would undo");
        assert!(!e.get("db").unwrap().off);
        drop(held);
    }
    crate::unary::off(&d, "db", true).await.unwrap();
    assert!(e.get("db").unwrap().off);
    crate::unary::off(&d, "db", false).await.unwrap();
    assert!(!e.get("db").unwrap().off);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A folder that cannot be emptied (a folder in it that refuses writes) and so cannot be removed.
#[cfg(unix)]
fn stuck_data(data: &std::path::Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let held = data.join("held");
    std::fs::create_dir_all(&held).unwrap();
    std::fs::write(held.join("row"), "x").unwrap();
    std::fs::set_permissions(&held, std::fs::Permissions::from_mode(0o555)).unwrap();
    held
}

#[cfg(unix)]
fn free(held: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(held, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A reset whose removal fails part-way does not put the instance back: nothing may start on what is left. The
/// error names what is left and the way on, and the note that a reset is under way stays until one finishes.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_that_fails_part_way_leaves_the_instance_off_and_says_what_is_left() {
    let (d, e, dir) = stack("resetfail");
    let data = e.stack().cluster_dir("db");
    let held = stuck_data(&data);
    let r = reset(&d, "db", None).await;
    assert!(!r.ok);
    assert!(
        r.error.contains(&data.display().to_string())
            && r.error.contains("stays turned off")
            && r.error
                .contains("`doze reset db` again, which puts it back as it was"),
        "{}",
        r.error
    );
    assert!(e.get("db").unwrap().off, "put back on the remains");
    assert!(e.wake("db", Cause::Command).await.is_err());
    let note = Place::of(&e.stack()).mark("db");
    assert!(note.is_file(), "nothing on disk says a reset is under way");
    free(&held);
    let again = reset(&d, "db", None).await;
    assert!(again.ok, "{}", again.error);
    assert!(!data.exists() && !note.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A daemon stopped in the middle of a reset left the note and part of the data: the next one finishes the reset
/// before anything starts, and says so in one line. One it cannot finish leaves the instance turned off.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_cut_short_is_finished_by_the_next_daemon() {
    let (_d, e, dir) = stack("resetcut");
    let data = e.stack().cluster_dir("db");
    let note = Place::of(&e.stack()).mark("db");
    std::fs::create_dir_all(data.join("base")).unwrap();
    Place::of(&e.stack()).write_mark("db").unwrap();
    let mut said = Vec::new();
    crate::resets_owed::finish(&e, &[], crate::resets_owed::START, &mut |line| {
        said.push(line)
    })
    .await;
    assert!(!data.exists() && !note.exists());
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].starts_with("finishing the reset of \"db\""));
    assert!(
        said[1].starts_with("finished the reset of \"db\""),
        "{said:?}"
    );
    assert!(!e.get("db").unwrap().off);
    // Nothing to finish: nothing said, nothing touched.
    std::fs::create_dir_all(data.join("base")).unwrap();
    crate::resets_owed::finish(&e, &[], crate::resets_owed::START, &mut |line| {
        said.push(line)
    })
    .await;
    assert!(data.join("base").is_dir() && said.len() == 2);
    // One that cannot be finished.
    let held = stuck_data(&data);
    Place::of(&e.stack()).write_mark("db").unwrap();
    crate::resets_owed::finish(&e, &[], crate::resets_owed::START, &mut |line| {
        said.push(line)
    })
    .await;
    assert!(said[3].contains("could not be finished"), "{said:?}");
    assert!(e.get("db").unwrap().off && note.is_file());
    free(&held);
    let _ = std::fs::remove_dir_all(&dir);
}

/// db was a container when its reset was cut short, and doze.hcl has it as something else now. Its folder is left
/// and it may start, but its container's volumes are not said to be gone: they are named, and stay in the note for
/// when it is a container again. What db holds after that is new, and no later daemon touches it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_container_that_became_something_else_keeps_what_its_reset_owes() {
    let (d, e, dir) = stack("resetkind");
    let data = e.stack().cluster_dir("db");
    let place = Place::of(&e.stack());
    std::fs::create_dir_all(data.join("base")).unwrap();
    let left = Owed {
        folders: vec![data.clone()],
        volumes: vec!["t-db-data".into()],
        stacks: vec!["t".into()],
        ..Owed::default()
    };
    place.write(&place.record("t-db"), "db", &left).unwrap();
    let mut said = Vec::new();
    let start = crate::resets_owed::START;
    crate::resets_owed::finish(&e, &[], start, &mut |line| said.push(line)).await;
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(!said[1].contains("its data is removed"), "{said:?}");
    assert!(
        said[1].contains("left volume t-db-data (of the container it was"),
        "{said:?}"
    );
    assert!(data.join("base").exists() && !e.get("db").unwrap().off);
    let owes = || place.owing("db", None).record.unwrap().owed.volumes;
    assert_eq!(owes(), ["t-db-data"]);
    // The next daemon, with what db has made since.
    std::fs::create_dir_all(data.join("new")).unwrap();
    crate::resets_owed::finish(&e, &[], start, &mut |line| said.push(line)).await;
    assert!(data.join("new").is_dir() && said.len() == 2, "{said:?}");
    // Its own reset deletes what it has made, and says the volume is left.
    e.set_off("db", true).await.unwrap();
    let r = reset(&d, "db", None).await;
    assert!(r.ok && !data.exists(), "{}", r.error);
    assert!(e.get("db").unwrap().off, "it was off before");
    let leaves = r.reset.unwrap().leaves;
    assert_eq!(leaves.first().unwrap().name, "t-db-data");
    assert_eq!(owes(), ["t-db-data"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A daemon asked to stop waits for work on an instance's data to end, says what it waits for, and gives up at its
/// bound, saying that too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_waits_for_work_under_way_up_to_its_bound() {
    let (d, _e, dir) = stack("stopwait");
    let mut said = Vec::new();
    let_work_end(
        &d,
        Duration::from_secs(5),
        std::future::pending(),
        &mut |line| said.push(line),
    )
    .await;
    assert!(said.is_empty(), "{said:?}");
    let held = d.claim("db", "reset").unwrap();
    let ending = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(held);
    });
    let from = std::time::Instant::now();
    let_work_end(
        &d,
        Duration::from_secs(5),
        std::future::pending(),
        &mut |line| said.push(line),
    )
    .await;
    let waited = from.elapsed();
    ending.await.unwrap();
    assert!(waited >= Duration::from_millis(250) && waited < Duration::from_secs(4));
    assert_eq!(
        said,
        ["waiting up to 5s before stopping: \"db\" is being reset"]
    );
    let _held = d.claim("db", "changed").unwrap();
    let from = std::time::Instant::now();
    let_work_end(
        &d,
        Duration::from_millis(200),
        std::future::pending(),
        &mut |line| said.push(line),
    )
    .await;
    assert!(from.elapsed() < Duration::from_secs(2));
    assert!(
        said[2].starts_with("stopping all the same: \"db\" is being changed"),
        "{said:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
