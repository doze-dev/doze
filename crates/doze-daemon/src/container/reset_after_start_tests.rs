//! A reset of a container that this daemon has just made ready. `doze reset` on a stack that is down asks for the plan
//! with no daemon, starts one, and sends the list; the daemon makes the container before the reset reaches it. What it
//! made and never ran is no one's data; what was there before still has to be agreed to.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::reset_tests::*;
use crate::{admin, resets_owed as owed};
use doze_containers_client::fake::FakeEngine;
use doze_engine::stack::Planner;
use serde_json::{Value, json};
use std::path::Path;

/// The unnamed volume of a container that was made again.
const NEW: &str = "b22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22bb22b";

/// db's container as it is just made: never started.
pub(super) fn never_started() -> Value {
    let mut c = made(OURS, "shop-db", &ours());
    c["ok"]["container"]["phase"] = "created".into();
    c
}

fn unnamed(name: &str, used_by: &[&str]) -> Value {
    let mut v = volume(name, json!({}), used_by);
    v["anonymous"] = true.into();
    v
}

/// The engine as `prepare` meets it: `there`, the container it has, and `had`, its volumes.
fn to_prepare(dir: &Path, there: Option<Value>, had: &[Value]) -> FakeEngine {
    let digest = format!("sha256:{}", "b".repeat(64));
    let image = json!({"ok": {"images": [{"digest": digest, "references": ["postgres:17"],
        "platform": {"os": "linux", "architecture": HERE}, "unique_bytes": 1, "shared_bytes": 0, "pulled_ms": 1}]}});
    let one = json!({"ok": {"volume": data(&[])}});
    let gone = fault("not-found", "no such container: shop-db");
    start(
        dir,
        &[
            always("container.inspect", &there.unwrap_or(gone)),
            always("container.stop", &done()),
            always("container.remove", &done()),
            always("image.list", &image),
            always("volume.list", &volumes(had)),
            always("volume.create", &one),
            always("container.create", &never_started()),
        ],
    )
}

/// What the daemon's reset meets: the container never started, and `had`.
fn to_reset(dir: &Path, container: &Value, had: &[Value]) -> FakeEngine {
    start(
        dir,
        &[
            always("container.inspect", container),
            on("volume.list", &volumes(had)),
            on("volume.list", &volumes(had)),
            always("volume.list", &volumes(&[])),
            always("container.stop", &fault("unchanged", "it is not running")),
            always("container.remove", &done()),
            always("volume.remove", &done()),
        ],
    )
}

/// The names in a plan made with no daemon.
fn plan_offline(dir: &Path, engine: FakeEngine) -> Option<Vec<String>> {
    let p = planner(dir, DB);
    let owed = p.place.owing("db", Some("shop-db")).owed();
    let found = p.reset_plan(&owed, true).unwrap();
    drop(engine);
    Some(found.deletes.iter().map(|i| i.name.clone()).collect())
}

/// A fresh checkout, or a container removed by hand with its volumes: nothing to delete, said the plan.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_that_started_the_daemon_is_not_refused_for_what_that_daemon_made() {
    let s = Scratch::new("made");
    let list = plan_offline(&s.0, willing(&s.0, false, &[], &[]));
    assert_eq!(list.as_deref(), Some(&[][..]));
    let (d, _e, p) = daemon(&s.0, DB);
    let engine = to_prepare(&s.0, None, &[]);
    p.prepare().unwrap();
    drop(engine);
    let its = [data(&[OURS]), unnamed(DRAWN, &[OURS])];
    let fake = to_reset(&s.0, &never_started(), &its);
    let r = admin::reset(&d, "db", list).await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(removed(&fake), ["shop-db-data", DRAWN]);
}

/// The container of a reset cut short had gone: the daemon that starts finishes that reset, then makes db ready again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_asked_again_after_it_was_finished_at_the_start_is_not_refused() {
    let s = Scratch::new("madehalf");
    let (_d, e, _p) = daemon(&s.0, DB);
    half_done(&e, &owes(&e));
    let list = plan_offline(&s.0, willing(&s.0, false, &[data(&[])], &[]));
    assert_eq!(list, agreed(&["shop-db-data"]));
    let (d, e, p) = daemon(&s.0, DB);
    let engine = start(
        &s.0,
        &[
            always("container.inspect", &fault("not-found", "none")),
            on("volume.list", &volumes(&[data(&[])])),
            always("volume.list", &volumes(&[])),
            always("volume.remove", &done()),
        ],
    );
    let mut said = Vec::new();
    let all = std::slice::from_ref(&p);
    owed::finish(&e, all, owed::START, &mut |l| said.push(l)).await;
    assert!(said[1].starts_with("finished"), "{said:?}");
    drop(engine);
    let engine = to_prepare(&s.0, None, &[]);
    p.prepare().unwrap();
    drop(engine);
    let _fake = to_reset(&s.0, &never_started(), &[data(&[OURS])]);
    let r = admin::reset(&d, "db", list).await;
    assert!(r.ok, "{}", r.error);
}

/// db's block changed while the stack was down, so its container is made again, with an unnamed volume of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_of_a_block_that_changed_meanwhile_takes_the_new_container_too() {
    let s = Scratch::new("madeagain");
    let before = [data(&[OURS]), unnamed(DRAWN, &[OURS])];
    let list = plan_offline(&s.0, willing(&s.0, true, &before, &[]));
    assert_eq!(list, listed());
    let (d, _e, p) = daemon(&s.0, DB);
    let older = made(OURS, "shop-db", &ours());
    let engine = to_prepare(&s.0, Some(older), &before);
    p.prepare().unwrap();
    assert_eq!(asked(&engine, "container.create").len(), 1);
    drop(engine);
    let its = [data(&[OURS]), unnamed(DRAWN, &[]), unnamed(NEW, &[OURS])];
    let fake = to_reset(&s.0, &never_started(), &its);
    let r = admin::reset(&d, "db", list).await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(removed(&fake), ["shop-db-data", DRAWN, NEW]);
}

/// Data that was there before this daemon is asked about, whatever container this daemon made to mount it; so is what
/// it made, once it has run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn older_data_and_what_has_run_must_still_be_agreed_to() {
    let s = Scratch::new("madeolder");
    let (d, e, p) = daemon(&s.0, DB);
    let engine = to_prepare(&s.0, None, &[data(&[])]);
    p.prepare().unwrap();
    assert!(asked(&engine, "volume.create").is_empty());
    drop(engine);
    let fake = to_reset(&s.0, &never_started(), &[data(&[OURS])]);
    let r = admin::reset(&d, "db", agreed(&[])).await;
    assert!(
        r.error
            .contains("it would also delete volume shop-db-data, which was not in"),
        "{}",
        r.error
    );
    assert!(removed(&fake).is_empty() && !note(&e).exists());
    drop(fake);

    let s = Scratch::new("maderan");
    let (d, _e, p) = daemon(&s.0, DB);
    let engine = to_prepare(&s.0, None, &[]);
    p.prepare().unwrap();
    drop(engine);
    let fake = to_reset(&s.0, &made(OURS, "shop-db", &ours()), &[data(&[OURS])]);
    let r = admin::reset(&d, "db", agreed(&[])).await;
    assert!(
        r.error.contains("container shop-db, volume shop-db-data"),
        "{}",
        r.error
    );
    assert!(removed(&fake).is_empty());
}

/// The start after a reset makes the container: the one it had, its id and its port, went.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_start_after_a_reset_makes_the_container_again() {
    let s = Scratch::new("madeafter");
    let (d, _e, p) = daemon(&s.0, DB);
    let engine = to_prepare(&s.0, None, &[]);
    p.prepare().unwrap();
    drop(engine);
    p.prepare().expect("made once");
    let engine = to_reset(&s.0, &never_started(), &[data(&[OURS])]);
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
    drop(engine);
    let engine = to_prepare(&s.0, None, &[]);
    p.prepare().unwrap();
    assert_eq!(
        asked(&engine, "container.create").len(),
        1,
        "not made again"
    );
}

/// Of a volume this daemon made nothing is lost until it has run; one of the same name that it only found, after a reset
/// had deleted its own, is somebody's data.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_made_before_a_reset_is_not_taken_for_new_after_it() {
    let s = Scratch::new("madestale");
    let (d, _e, p) = daemon(&s.0, DB);
    let engine = to_prepare(&s.0, None, &[]);
    p.prepare().unwrap();
    drop(engine);
    let engine = to_reset(&s.0, &never_started(), &[data(&[OURS])]);
    let r = admin::reset(&d, "db", agreed(&[])).await;
    assert!(r.ok, "{}", r.error);
    drop(engine);
    let engine = to_prepare(&s.0, None, &[data(&[])]);
    p.prepare().unwrap();
    assert!(asked(&engine, "volume.create").is_empty());
    drop(engine);
    let fake = to_reset(&s.0, &never_started(), &[data(&[OURS])]);
    let r = admin::reset(&d, "db", agreed(&[])).await;
    assert!(
        r.error.contains("it would also delete volume shop-db-data"),
        "{}",
        r.error
    );
    assert!(removed(&fake).is_empty());
}

/// Where db answers is asked on the daemon's async threads: it never waits for the making or the deleting.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_endpoint_does_not_wait_for_a_container_being_made_or_reset() {
    let s = Scratch::new("endpoint");
    let (_d, e, p) = daemon(&s.0, DB);
    let engine = to_prepare(&s.0, None, &[]);
    p.prepare().unwrap();
    drop(engine);
    let (tell, told) = std::sync::mpsc::channel();
    let _making = crate::lock(&p.work);
    let (other, ctx) = (p.clone(), e.ctx_for("db"));
    std::thread::spawn(move || {
        let _ = tell.send(other.endpoint(&ctx).is_some());
    });
    let said = told.recv_timeout(std::time::Duration::from_secs(5));
    assert_eq!(said, Ok(true), "it waited for the work on db");
}

/// A container that was made ready before, and an engine that hangs since: the start is over after one silence, and says so.
#[test]
fn one_that_was_ready_is_not_started_in_an_engine_that_hangs() {
    let s = Scratch::new("madesilent");
    let p = planner(&s.0, DB);
    let engine = to_prepare(&s.0, None, &[]);
    p.prepare().unwrap();
    engine.hold("hello");
    let why = p.prepare().unwrap_err();
    assert!(why.contains("does not answer"), "{why}");
}
