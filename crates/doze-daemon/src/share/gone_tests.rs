//! A shared container emptied, with the containers engine a scripted one: a reset, one cut short at every step, and
//! what the projects are told.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::super::fake::{Seen, Shared, daemon_of, echoes, folder};
use crate::container::reset_tests::{
    HELLO, OURS, always, asked, done, fault, on, removed, volume, volumes,
};
use crate::reset_note::{Owed, Place};
use crate::share::Limits;
use doze_bind::Addressing;
use doze_containers_client::fake::FakeEngine;
use doze_control::{Op, Request, Response, ShareProject, fault as code};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const DATA: &str = "shared.db.data";

async fn contained(dir: &Path, seen: Arc<Seen>) -> Shared {
    seen.contained.store(true, Ordering::SeqCst);
    let limits = Limits {
        answer: Duration::from_secs(5),
        start: Duration::ZERO,
        again: Duration::from_millis(20),
        ..Limits::default()
    };
    daemon_of(dir, Addressing::Off, limits, seen).await
}

fn labels() -> Value {
    json!({"dev.doze.stack": "shared", "dev.doze.block": "db"})
}

fn made() -> Value {
    json!({"ok": {"container": {"id": OURS, "name": "shared.db", "image": "echo:1", "image_digest":
        format!("sha256:{}", "b".repeat(64)), "phase": "asleep", "created_ms": 1, "started_ms": 2,
        "request": {"labels": labels()}, "sleep": {"rule": "never"}}}})
}

fn data() -> Value {
    volume(DATA, labels(), &[])
}

/// An engine with db's container, or without. Its volume is there for the first `looks`. The engine does what it is
/// asked, but for a stop when it is `deaf`.
fn engine(dir: &Path, container: bool, looks: usize, deaf: bool) -> FakeEngine {
    let inspect = match container {
        true => made(),
        false => fault("not-found", "no such container: shared.db"),
    };
    let stop = match deaf {
        true => fault("internal", "the disk went away"),
        false => done(),
    };
    let mut lines = vec![HELLO.to_owned()];
    lines.extend((0..looks).map(|_| on("volume.list", &volumes(&[data()]))));
    lines.extend([
        always("container.inspect", &inspect),
        always("volume.list", &volumes(&[])),
        always("container.stop", &stop),
        always("container.remove", &done()),
        always("volume.remove", &done()),
    ]);
    let at = crate::container::engine_socket(&dir.join("home"));
    FakeEngine::start(at.parent().unwrap(), &lines.join("\n")).unwrap()
}

async fn reset(s: &Shared, agreed: Option<&[&str]>) -> Response {
    let agreed = agreed.map(|a| a.iter().map(|n| (*n).to_owned()).collect());
    crate::unary::answer(&s.d, &Request::reset("db", agreed)).await
}

const ALL: Option<&[&str]> = Some(&["shared.db", DATA]);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_empties_it_and_keeps_its_name_port_and_projects() {
    let seen = Arc::<Seen>::default();
    let s = contained(&folder("reset"), seen.clone()).await;
    let first = s.told(Op::ShareReady, "db", "shop").await;
    let fake = engine(&s.dir, true, 2, false);
    // Nothing goes that nobody agreed to, and it runs on.
    for agreed in [None, Some(&["shared.db"][..])] {
        let r = reset(&s, agreed).await;
        assert!(!r.ok && r.error.contains("nothing of db was removed"));
        assert!(echoes(&first.address).await && removed(&fake).is_empty());
    }
    drop(fake);
    let fake = engine(&s.dir, true, 2, false);
    let r = reset(&s, ALL).await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(removed(&fake), [DATA]);
    seen.emptied("db");
    let again = s.told(Op::ShareReady, "db", "shop").await;
    assert_eq!(again.address, first.address);
    assert_ne!(again.data, first.data);
    assert!(echoes(&again.address).await);
    assert_eq!(s.view("db").await.used_by, [s.project("shop")]);
    let r = crate::unary::answer(&s.d, &Request::reset("nobody", None)).await;
    assert_eq!(r.code, code::NOT_FOUND);
    s.end().await;
}

/// Where the daemon died, as the first table of `crate::reset_note` has it: the record, the container, the volume.
const DIED: [(&str, bool, bool, bool); 6] = [
    ("before the record is written", false, true, true),
    ("after the record is written", true, true, true),
    ("after the container went", true, false, true),
    ("after the volume went", true, false, false),
    ("before the record went", true, false, false),
    ("after the record went", false, false, false),
];

fn note(dir: &Path) -> (Place, PathBuf) {
    let home = dir.join("home");
    let cfg = doze_projects::shared::config(&home);
    let stack = doze_engine::Engine::builder("shared", dir)
        .home(&home)
        .state_file(cfg.with_file_name(".doze").join("state.json"))
        .build()
        .unwrap()
        .stack();
    let place = Place::of(&stack);
    let at = place.record("shared.db");
    (place, at)
}

fn half_done(dir: &Path) -> PathBuf {
    let (place, at) = note(dir);
    let owed = Owed {
        folders: vec![place.data("db")],
        containers: vec!["shared.db".into()],
        volumes: vec![DATA.into()],
        stacks: vec!["shared".into()],
        empty: true,
    };
    place.write(&at, "db", &owed).unwrap();
    at
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wherever_the_daemon_dies_the_next_one_finishes_the_reset_before_anybody_gets_in() {
    for (i, (dies, written, container, volume)) in DIED.into_iter().enumerate() {
        for off in [false, true] {
            let seen = Arc::<Seen>::default();
            let s = contained(&folder(&format!("cut{i}{off}")), seen.clone()).await;
            let first = s.told(Op::ShareReady, "db", "shop").await;
            assert!(!off || s.act(Op::Off, "db").await.ok);
            let dir = s.stopped().await;
            let at = written.then(|| half_done(&dir));
            let fake = engine(&dir, container, usize::from(volume), false);
            // What went is gone, and what is left goes now.
            let empty = written || !volume;
            if empty {
                seen.emptied("db");
            }
            let s = contained(&dir, seen).await;
            assert!(!at.is_some_and(|at| at.exists()), "{dies}");
            let expects: &[&str] = if written && volume { &[DATA] } else { &[] };
            assert_eq!(removed(&fake), expects, "{dies}");
            assert_eq!(s.view("db").await.disabled, off, "{dies}");
            if off {
                assert!(s.act(Op::On, "db").await.ok, "{dies}");
            }
            let again = s.told(Op::ShareReady, "db", "shop").await;
            assert_eq!(again.address, first.address, "{dies}");
            assert_eq!(again.data != first.data, empty, "{dies}");
            s.end().await;
        }
    }
}

/// The engine fails at it: nothing starts on what is left, whoever asks and whichever daemon, and the reset asked for
/// again puts all of it right.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_is_half_done_stays_shut_until_it_is_finished() {
    let seen = Arc::<Seen>::default();
    let s = contained(&folder("half"), seen.clone()).await;
    let first = s.told(Op::ShareReady, "db", "shop").await;
    let other = s.told(Op::ShareReady, "other", "shop").await;
    let fake = engine(&s.dir, true, 2, true);
    assert!(!reset(&s, ALL).await.ok);
    drop(fake);
    let mut s = s;
    for next in [false, true] {
        if next {
            let dir = s.stopped().await;
            let _fake = engine(&dir, true, 2, true);
            s = contained(&dir, seen.clone()).await;
        }
        assert!(note(&s.dir).1.is_file());
        let r = s.call(Op::ShareReady, s.ask("db", "shop")).await;
        assert!(
            r.error.contains("`doze containers reset db`") && !r.error.contains("`doze reset"),
            "{}",
            r.error
        );
        assert_ne!(r.code, code::OFF);
        assert!(!s.act(Op::On, "db").await.ok);
        assert!(!echoes(&first.address).await && echoes(&other.address).await);
    }
    let fake = engine(&s.dir, true, 2, false);
    let r = reset(&s, ALL).await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(asked(&fake, "volume.remove").len(), 1);
    seen.emptied("db");
    let again = s.told(Op::ShareReady, "db", "shop").await;
    assert!(again.address == first.address && again.data != first.data);
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_with_no_doze_hcl_is_let_go_of_by_a_person_alone() {
    let s = contained(&folder("letgo"), Arc::default()).await;
    s.told(Op::ShareReady, "db", "shop").await;
    let shop = s.project("shop");
    let file = Path::new(&shop.dir).join("doze.hcl");
    let _fake = engine(&s.dir, true, 1, false);
    let rm = |release: &[&ShareProject]| Request {
        release: release.iter().map(|p| p.dir.clone()).collect(),
        ..Request::remove("db", false)
    };
    // It has one, whatever the person saw.
    let r = crate::unary::answer(&s.d, &rm(&[&shop])).await;
    assert_eq!(r.code, code::IN_USE);
    assert!(!r.error.contains("has no doze.hcl"), "{}", r.error);
    std::fs::remove_file(&file).unwrap();
    let r = crate::unary::answer(&s.d, &rm(&[])).await;
    assert_eq!(r.code, code::IN_USE);
    let said = format!("shop's folder {} has no doze.hcl now", shop.dir);
    assert!(r.error.contains(&said), "{}", r.error);
    assert!(s.record().contains("\"db\""));
    let r = crate::unary::answer(&s.d, &rm(&[&shop])).await;
    assert!(r.ok, "{}", r.error);
    assert!(!s.record().contains("\"db\""));
    s.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleted_with_its_data_when_nobody_uses_it() {
    let s = contained(&folder("wipe"), Arc::default()).await;
    s.told(Op::ShareReady, "db", "shop").await;
    let wipe = |agreed: Option<&[&str]>| Request {
        agreed: agreed.map(|a| a.iter().map(|n| (*n).to_owned()).collect()),
        ..Request::remove("db", true)
    };
    let fake = engine(&s.dir, true, 2, false);
    let r = crate::unary::answer(&s.d, &wipe(ALL)).await;
    assert_eq!(r.code, code::IN_USE);
    s.keeps("shop", &[]).await;
    let r = crate::unary::answer(&s.d, &wipe(None)).await;
    assert!(!r.ok && removed(&fake).is_empty());
    assert!(s.record().contains("\"db\""));
    drop(fake);
    let fake = engine(&s.dir, true, 2, false);
    let r = crate::unary::answer(&s.d, &wipe(ALL)).await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(removed(&fake), [DATA]);
    assert_eq!(
        r.result,
        "the shared container db is gone, with everything in it"
    );
    assert!(!s.record().contains("\"db\""));
    s.end().await;
}

/// The image keeps its data in a volume that no block names: it stays, it is named, and the next container of the name
/// is made on it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_deleted_without_its_data_leaves_word_of_its_unnamed_volume() {
    let s = contained(&folder("unnamed"), Arc::default()).await;
    s.told(Op::ShareReady, "db", "shop").await;
    let drawn = "a11a".to_owned() + &"0".repeat(60);
    let mut there = made();
    let mount = json!({"Volume": {"name": drawn, "target": "/var/lib/db", "read_only": false, "nocopy": false}});
    there["ok"]["container"]["request"]["mounts"] = json!([mount]);
    let unnamed =
        json!({"name": drawn, "bytes": 9, "used_by": [OURS], "anonymous": true, "labels": {}});
    let lines = [
        HELLO.to_owned(),
        always("container.inspect", &there),
        always("volume.list", &volumes(&[unnamed])),
        always("container.stop", &done()),
        always("container.remove", &done()),
    ];
    let at = crate::container::engine_socket(&s.dir.join("home"));
    let fake = FakeEngine::start(at.parent().unwrap(), &lines.join("\n")).unwrap();
    s.keeps("shop", &[]).await;
    let r = crate::unary::answer(&s.d, &Request::remove("db", false)).await;
    assert!(r.ok, "{}", r.error);
    assert!(r.result.contains(&drawn), "{}", r.result);
    assert!(
        !r.result.contains(DATA),
        "there is none of that name: {}",
        r.result
    );
    assert!(removed(&fake).is_empty());
    // Beside its block's data, in the one stack's folder there is.
    let mut stacks = std::fs::read_dir(s.dir.join("home/projects")).unwrap();
    let kept = stacks.next().unwrap().unwrap().path().join("clusters/db");
    let kept = std::fs::read_to_string(kept.join(crate::container::kept::FILE)).unwrap();
    assert!(kept.contains(&drawn), "{kept}");
    s.end().await;
}

/// The engine does not delete it: it is still this daemon's, which stops it when it ends. Its instance is gone by then, so
/// nothing else would.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_could_not_be_deleted_is_stopped_at_the_daemons_end() {
    let s = contained(&folder("notgone"), Arc::default()).await;
    s.told(Op::ShareReady, "db", "shop").await;
    let fake = engine(&s.dir, true, 1, false);
    let no = fault("internal", "the disk went away");
    fake.answer(&always("container.remove", &no)).unwrap();
    s.keeps("shop", &[]).await;
    let r = crate::unary::answer(&s.d, &Request::remove("db", false)).await;
    assert!(r.error.contains("the disk went away"), "{r:?}");
    assert!(s.record().contains("\"db\""));
    let stops = asked(&fake, "container.stop").len();
    crate::container::stop_all_left(&s.d.inner.containers.now(), &Default::default()).await;
    assert_eq!(asked(&fake, "container.stop").len(), stops + 1);
    // Asked again, it goes.
    fake.answer(&always("container.remove", &done())).unwrap();
    let r = crate::unary::answer(&s.d, &Request::remove("db", false)).await;
    assert!(r.ok, "{}", r.error);
    assert!(s.d.inner.containers.now().is_empty());
    s.end().await;
}

/// While the engine deletes it no list has it, so a daemon that ends waits for that, and leaves none running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_daemon_that_ends_waits_for_the_one_that_is_being_deleted() {
    let s = contained(&folder("goes"), Arc::default()).await;
    s.told(Op::ShareReady, "db", "shop").await;
    let fake = engine(&s.dir, true, 1, false);
    fake.answer(&always("container.remove", &done())).unwrap();
    fake.hold("container.remove");
    s.keeps("shop", &[]).await;
    let d = s.d.clone();
    let gone =
        tokio::spawn(async move { crate::unary::answer(&d, &Request::remove("db", false)).await });
    while !s.d.inner.containers.now().is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    let mut said = Vec::new();
    let brief = std::time::Duration::from_millis(300);
    crate::admin::let_work_end(&s.d, brief, std::future::pending(), &mut |l| said.push(l)).await;
    assert!(
        said.iter().any(|l| l.contains("\"db\" is being removed")),
        "{said:?}"
    );
    fake.let_go("container.remove");
    let r = gone.await.unwrap();
    assert!(r.ok, "{}", r.error);
    s.end().await;
}
