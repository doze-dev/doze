#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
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

/// Takes every heavy place, so a reset waits before its wipe; dropping the sender gives them back.
async fn fill_heavy_places(d: &Daemon) -> mpsc::Sender<()> {
    let (free, held) = mpsc::channel::<()>();
    let held = std::sync::Arc::new(std::sync::Mutex::new(held));
    for _ in 0..crate::HEAVY {
        let (d, held) = (d.clone(), std::sync::Arc::clone(&held));
        tokio::spawn(async move {
            let _ = d
                .heavy(move || {
                    let _ = held.lock().unwrap().recv();
                })
                .await;
        });
    }
    while d.inner.heavy.available_permits() > 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    free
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

    let free = fill_heavy_places(&d).await;
    let resetting = {
        let d = d.clone();
        tokio::spawn(async move { reset(&d, "db").await })
    };
    for _ in 0..2000 {
        if e.get("db").is_some_and(|i| i.off) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let woke = e.wake("db", Cause::Command).await;
    assert!(
        woke.is_err(),
        "a wake during a reset started the instance on the data being deleted"
    );
    let second = reset(&d, "db").await;
    assert!(
        !second.ok && second.error.contains("try again"),
        "{second:?}"
    );
    assert!(data.join("row").exists(), "the wipe ran before its turn");

    drop(free);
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

/// An instance that was off before its reset is still off after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_leaves_an_instance_that_was_off_turned_off() {
    let (d, e, dir) = stack("reset-off");
    e.set_off("db", true).await.unwrap();
    let done = reset(&d, "db").await;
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
    let request = while_kept_off(&d, "db", "reset", move || async move {
        // Real work on a blocking thread, as a wipe of a big folder is.
        let _ = owned
            .heavy(move || {
                w.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = wait.recv();
                w.store(false, std::sync::atomic::Ordering::SeqCst);
            })
            .await;
    });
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
async fn a_reset_during_a_migrate_says_a_migrate_is_under_way() {
    let (d, e, dir) = stack("resetmig");
    let _migrating = d.claim("db", "migrated").unwrap();
    let r = reset(&d, "db").await;
    assert!(!r.ok);
    assert!(
        r.error.contains("is being migrated right now") && r.error.contains("cannot be reset"),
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
    let r = reset(&d, "db").await;
    assert!(r.ok, "{}", r.error);
    assert!(!data.exists() && !note.exists());
    assert!(aside.is_dir() && other.is_dir());
    let _ = std::fs::remove_dir_all(&dir);
}

/// `doze on` and `doze off` are refused while the instance is being reset or migrated: an on would put it back
/// into the run under the work, and an off would be undone when the work ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn on_and_off_are_refused_while_the_instance_is_worked_on() {
    let (d, e, dir) = stack("onoff");
    for doing in ["reset", "migrated"] {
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
