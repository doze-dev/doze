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

/// Work on an instance that is given up half-way (the client that asked hung up) leaves the instance in the run:
/// it used to stay turned off, refusing every wake, until someone turned it on by hand.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn work_given_up_half_way_puts_the_instance_back() {
    let (d, e, dir) = stack("givenup");
    let kept = while_kept_off(&d, "db", "reset", std::future::pending::<()>);
    assert!(
        tokio::time::timeout(Duration::from_millis(500), kept)
            .await
            .is_err()
    );
    let from = std::time::Instant::now();
    while e.get("db").is_some_and(|i| i.off) {
        assert!(
            from.elapsed() < Duration::from_secs(5),
            "the instance stayed turned off"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(d.claim("db", "reset").is_ok(), "the name is still held");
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
