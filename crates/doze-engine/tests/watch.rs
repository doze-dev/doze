//! E2: `watch` restarts a running service when a file it watches changes (Go's `startWatch`), journalled with cause
//! `watch` naming the path; a stopped service is not watched. What a save does in each state a service can be in is a
//! table, for one that a task builds and for one that is built by being started.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

mod common;

use common::*;
use doze_engine::events::Kind;
use doze_engine::tasks::TaskSpec;
use doze_engine::{Cause, Engine, Service, State};
use std::time::Duration;

fn drain(rx: &mut tokio::sync::broadcast::Receiver<doze_engine::Event>) -> Vec<doze_engine::Event> {
    let mut out = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        out.push(ev);
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_changed_file_restarts_the_service_and_says_which() {
    let d = Dir::new("watchrestart");
    let src = d.file("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("main.go"), "package main").unwrap();
    let e = Engine::builder("t", d.path())
        .service(svc("api", listener(&d, 0)).watch(&src, &["**/*.go"]))
        .build()
        .unwrap();
    let mut rx = e.events();
    e.wake("api", Cause::Command).await.unwrap();
    let first = pid_of(&e, "api");
    tokio::time::sleep(Duration::from_millis(1200)).await;
    std::fs::write(src.join("notes.txt"), "not watched").unwrap();
    std::fs::write(src.join("main.go"), "package main // edited").unwrap();
    let restarted = eventually(Duration::from_secs(10), || {
        e.get("api")
            .is_some_and(|i| i.state == State::Active || i.state == State::Idle)
            && pid_of(&e, "api") != first
    })
    .await;
    assert!(restarted, "the edit restarted it");
    let second = pid_of(&e, "api");
    let path = src.join("main.go").to_string_lossy().into_owned();
    let got: Vec<(Kind, Cause)> = drain(&mut rx)
        .into_iter()
        .filter(|ev| matches!(ev.kind, Kind::Sleep | Kind::Wake))
        .map(|ev| (ev.kind, ev.cause))
        .collect();
    assert_eq!(
        got,
        [
            (Kind::Wake, Cause::Command),
            (Kind::Sleep, Cause::Watch(path.clone())),
            (Kind::Wake, Cause::Watch(path))
        ]
    );
    // Stopped, it is no longer watched: an edit wakes nothing.
    e.stop("api", Cause::Command).await.unwrap();
    std::fs::write(src.join("main.go"), "package main // again").unwrap();
    tokio::time::sleep(Duration::from_millis(3000)).await;
    assert_eq!(e.get("api").unwrap().state, State::Reaped);
    e.shutdown().await;
    assert!(all_gone(&[first, second]).await);
}

/// A shop: `web` needs `orders`, which needs `catalog`; each watches its own folder. `catalog` is good while the file
/// `good` is there: a task builds it (`built`), or it is built by being started.
fn shop(d: &Dir, built: bool) -> Engine {
    let good = d.file("good").to_string_lossy().into_owned();
    for one in ["catalog", "orders", "web"] {
        std::fs::create_dir_all(d.file(one)).unwrap();
        std::fs::write(d.file(one).join("main.go"), "package main").unwrap();
    }
    let watched = |s: Service, name: &str| s.watch(d.file(name), &["*.go"]);
    let b = Engine::builder("t", d.path())
        .service(watched(svc("web", listener(d, 0)), "web").needs("orders"))
        .service(watched(svc("orders", listener(d, 0)), "orders").needs("catalog"));
    let b = if built {
        let build = TaskSpec::new(run(&["check", &good]), d.file("catalog")).inputs(&["*.go"]);
        b.service(watched(svc("catalog", listener(d, 0)), "catalog").needs("build"))
            .service(Service::task("build", build))
    } else {
        let mut spec = listener(d, 0);
        spec.run = run(&["listenif", &good]);
        b.service(watched(svc("catalog", spec), "catalog"))
    };
    b.build().unwrap()
}

/// Saves the catalog, right or with a mistake in it. The first look at a folder is over when this is called.
async fn save(d: &Dir, good: bool) {
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let _ = std::fs::remove_file(d.file("good"));
    if good {
        std::fs::write(d.file("good"), "").unwrap();
    }
    let main = d.file("catalog").join("main.go");
    let more = std::fs::read_to_string(&main).unwrap() + " // edited";
    std::fs::write(main, more).unwrap();
}

fn is(e: &Engine, name: &str, up: bool) -> bool {
    let state = e.get(name).unwrap().state;
    if up {
        state.running()
    } else {
        state == State::Failed
    }
}

const LONG: Duration = Duration::from_secs(20);

fn titles(e: &Engine, name: &str) -> Vec<String> {
    let conditions = e.get(name).unwrap().conditions;
    conditions.into_iter().map(|c| c.title).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mistake_leaves_the_built_one_running_and_the_next_good_save_replaces_it_alone() {
    let d = Dir::new("watchbuilt");
    std::fs::write(d.file("good"), "").unwrap();
    let e = shop(&d, true);
    e.wake("web", Cause::Command).await.unwrap();
    let pids = ["web", "orders", "catalog"].map(|n| pid_of(&e, n));
    save(&d, false).await;
    assert!(eventually(LONG, || !titles(&e, "catalog").is_empty()).await);
    assert_eq!(
        titles(&e, "catalog"),
        ["runs as it was before main.go was saved: build failed (doze logs build)"]
    );
    assert!(is(&e, "build", false));
    assert_eq!(["web", "orders", "catalog"].map(|n| pid_of(&e, n)), pids);
    save(&d, true).await;
    let replaced = || pid_of(&e, "catalog") != pids[2] && is(&e, "catalog", true);
    assert!(eventually(LONG, replaced).await, "the mended one runs");
    assert!(titles(&e, "catalog").is_empty());
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(["web", "orders"].map(|n| pid_of(&e, n)), pids[..2]);
    e.shutdown().await;
}

/// Each way in which nothing of it runs for a mistake, and that a good save brings it back, and what had failed with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_good_save_brings_back_what_a_mistake_kept_from_starting() {
    for built in [true, false] {
        // The first start of all of it finds the mistake.
        let d = Dir::new(&format!("watchfirst{built}"));
        let e = shop(&d, built);
        e.wake("web", Cause::Command).await.unwrap_err();
        for n in ["web", "orders", "catalog"] {
            assert!(is(&e, n, false), "{n}, built {built}");
        }
        save(&d, true).await;
        let all = || ["web", "orders", "catalog"].iter().all(|n| is(&e, n, true));
        assert!(
            eventually(LONG, all).await,
            "built {built}: {:?}",
            e.snapshot()
        );
        e.shutdown().await;
    }
    // Built by being started, it goes down with the mistake; what needs it runs on.
    let d = Dir::new("watchstarted");
    std::fs::write(d.file("good"), "").unwrap();
    let e = shop(&d, false);
    e.wake("web", Cause::Command).await.unwrap();
    let others = ["web", "orders"].map(|n| pid_of(&e, n));
    save(&d, false).await;
    assert!(eventually(LONG, || is(&e, "catalog", false)).await);
    save(&d, true).await;
    assert!(eventually(LONG, || is(&e, "catalog", true)).await);
    assert_eq!(["web", "orders"].map(|n| pid_of(&e, n)), others);
    e.shutdown().await;
}

/// What a person put down stays down, whatever is saved: also one that had failed before that.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_wakes_nothing_that_was_put_down() {
    for fails in [true, false] {
        for how in ["stop", "off", "all"] {
            let d = Dir::new(&format!("watchdown{fails}{how}"));
            if !fails {
                std::fs::write(d.file("good"), "").unwrap();
            }
            let e = shop(&d, false);
            assert_eq!(e.wake("catalog", Cause::Command).await.is_err(), fails);
            match how {
                "stop" => e.stop("catalog", Cause::Command).await.unwrap(),
                "off" => e.set_off("catalog", true).await.unwrap(),
                _ => e.stop_all(Cause::Command).await,
            }
            save(&d, true).await;
            tokio::time::sleep(Duration::from_millis(3000)).await;
            assert!(!is(&e, "catalog", true), "fails {fails}, {how}");
            e.shutdown().await;
        }
    }
}
