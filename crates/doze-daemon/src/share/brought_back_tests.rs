//! Apps that were stopped for want of a shared container, against a stand-in for the daemon that runs it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::Daemon;
use crate::share::moved::Waiting;
use crate::share::stand_in::{NAME, StandIn, State};
use crate::share::using::tests::*;
use doze_control::fault;
use doze_engine::stack::When;
use doze_engine::tasks::TaskSpec;
use doze_engine::{Cause, Engine, ProcessSpec, Service};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CACHE: &str = "valkey-9";

/// Longer than the first pause before another try.
const A_WHILE: Duration = Duration::from_secs(3);

/// `api` needs `db` and `cache`, which is asked for first, `job` needs `cache` alone, and `page`
/// the task `fill` that does; both containers are shared. Only
/// the test stops anything.
fn both(n: u8) -> World {
    let dir = folder(n);
    let hidden = StandIn::at(&socket(&dir));
    let d = tokio::task::block_in_place(|| {
        let joins = joins(&dir);
        let cache =
            "container \"cache\" {\n  image = \"valkey:9\"\n  port = 6379\n  shared = true\n}\n";
        let cfg = read_as(&dir, &joins, &format!("{}{cache}", hcl(true)));
        let share = |b: &str| joins.share(cfg.instance(b).unwrap()).unwrap();
        let app = || ProcessSpec::new(["/bin/sh", "-c", "exec sleep 600"], &dir);
        let fill = TaskSpec::new(["/bin/sh", "-c", ":"], &dir);
        let api = Service::process("api", app())
            .needs_when("cache", When::Healthy)
            .needs_when("db", When::Healthy);
        let e = Engine::builder("shop", dir.join("state"))
            .service(Service::outside("db", share("db")))
            .service(Service::outside("cache", share("cache")))
            .service(api)
            .service(Service::process("job", app()).needs_when("cache", When::Healthy))
            .service(Service::task("fill", fill).needs("cache"))
            .service(Service::process("page", app()).needs("fill"))
            .build()
            .unwrap();
        let info = crate::StackInfo::default();
        let d = Daemon::at(e, Default::default(), info, dir.join("shop.sock"));
        d.with_uses(joins.uses())
    });
    assert_eq!(d.inner.uses["cache"].name(), CACHE);
    World {
        hidden: Some(hidden),
        watch: tokio::task::JoinSet::new(),
        dir,
        d,
    }
}

/// `names` were awake when that daemon went.
async fn stopped(w: &World, names: &[&str]) -> Arc<Waiting> {
    for name in names {
        w.wake(name).await.unwrap();
    }
    let waiting = Arc::new(Waiting::default());
    waiting.absent(&w.d, "it is gone").await;
    assert!(names.iter().all(|name| !w.running(name)));
    w.hidden().now().readied.clear();
    waiting
}

fn readied(w: &World, name: &str) -> usize {
    let now = w.hidden().now();
    now.readied.iter().filter(|n| *n == name).count()
}

fn unready(w: &World, name: &str, code: &'static str) {
    let why = format!("{name} cannot be had");
    w.hidden().now().unready.insert(name.into(), (code, why));
}

/// One of the two is back first: the app waits for the other, though it is not on its way and another app runs again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_app_that_uses_two_waits_for_both() {
    let w = both(51);
    let waiting = stopped(&w, &["api", "job"]).await;
    {
        let mut now = w.hidden().now();
        now.refuses = "another program has its port".into();
        now.only = Some(NAME.into());
    }
    let settles = tokio::spawn({
        let (waiting, d) = (waiting.clone(), w.d.clone());
        async move { waiting.settle(&d).await }
    });
    w.until("job runs", || w.running("job")).await;
    tokio::time::sleep(A_WHILE).await;
    assert!(!w.running("api"));
    let woken = readied(&w, CACHE);
    w.hidden().now().refuses.clear();
    w.until("api runs", || w.running("api")).await;
    settles.await.unwrap();
    assert_eq!(woken, 2, "for job alone");
    w.end().await;
}

/// The other one is where it was and does not get ready at first, which the app's own start says.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_that_fails_for_the_other_one_is_tried_again_and_wakes_only_that_one() {
    let w = both(52);
    let waiting = stopped(&w, &["api"]).await;
    unready(&w, NAME, "");
    waiting.settle(&w.d).await;
    w.until("it was tried", || readied(&w, NAME) >= 1).await;
    // Its start is no try of `api`.
    w.wake("job").await.unwrap();
    let before = readied(&w, CACHE);
    w.until("it was tried again", || readied(&w, NAME) >= 3)
        .await;
    assert_eq!(readied(&w, CACHE), before, "a try wakes nothing else");
    assert!(waiting.any(&w.d));
    w.hidden().now().unready.clear();
    w.until("api runs", || w.running("api")).await;
    w.until("it waits no more", || !waiting.any(&w.d)).await;
    w.end().await;
}

/// The task in between failed for want of the container so often that nothing but a person starts it: the app is not kept
/// down by that.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_it_needs_and_failed_for_the_same_want_is_started_too() {
    let w = both(56);
    let waiting = Arc::new(Waiting::default());
    unready(&w, CACHE, "");
    for _ in 0..8 {
        w.d.engine().wake("fill", Cause::Command).await.unwrap_err();
    }
    waiting.keep(&w.d, vec!["page".into()]);
    w.hidden().now().unready.clear();
    let refused = w.wake("page").await.unwrap_err();
    assert!(refused.contains("fill"), "{refused}");
    waiting.settle(&w.d).await;
    w.until("page runs", || w.running("page")).await;
    w.end().await;
}

/// What a person turned off is no reason to try again, nor to have its daemon started.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_container_that_a_person_turned_off_is_asked_for_once() {
    let w = both(53);
    let waiting = stopped(&w, &["api"]).await;
    unready(&w, NAME, fault::OFF);
    waiting.settle(&w.d).await;
    w.until("it was asked for", || readied(&w, NAME) >= 1).await;
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(readied(&w, NAME), 1);
    assert!(!waiting.any(&w.d));
    assert!(!w.running("api"));
    w.end().await;
}

/// Between two tries a person started it, and it went to sleep since: nothing wakes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_ran_meanwhile_is_not_woken_again() {
    let w = both(54);
    let waiting = stopped(&w, &["api"]).await;
    unready(&w, NAME, "");
    waiting.settle(&w.d).await;
    w.until("it was tried", || readied(&w, NAME) >= 1).await;
    w.hidden().now().unready.clear();
    w.wake("api").await.unwrap();
    w.d.engine().stop("api", Cause::Command).await.unwrap();
    assert!(!waiting.any(&w.d));
    tokio::time::sleep(A_WHILE).await;
    assert!(!w.running("api"));
    w.end().await;
}

/// The daemon was stopped on purpose and cannot be started: the apps that are stopped for that are what it is started for,
/// again and again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn while_an_app_waits_the_daemon_is_started_again() {
    use std::os::unix::fs::PermissionsExt as _;
    let mut w = world(55, |_| {});
    w.wake("api").await.unwrap();
    let doze = w.dir.join("no-such-doze");
    let tries = w.dir.join("tries");
    let run = format!("#!/bin/sh\necho tried >> '{}'\nexit 1\n", tries.display());
    std::fs::write(&doze, run).unwrap();
    std::fs::set_permissions(&doze, std::fs::Permissions::from_mode(0o755)).unwrap();
    let state = w.hidden().state.clone();
    drop(w.hidden.take());
    let tried = || std::fs::read_to_string(&tries).map_or(0, |t| t.lines().count());
    w.until("it is started again", || tried() >= 3).await;
    assert!(!w.running("api"), "it does not dial what is not there");
    w.hidden = Some(StandIn::with(&socket(&w.dir), state));
    w.until("api runs", || w.running("api")).await;
    w.end().await;
}

/// `api` stopped for want of the container, and its start tried in the moment when the next daemon is gone too.
async fn failed_in_the_gap(n: u8) -> (World, Arc<Waiting>, Arc<Mutex<State>>) {
    let mut w = world(n, |_| {});
    // Only this test wakes and stops anything.
    w.watch.abort_all();
    let waiting = stopped(&w, &["api"]).await;
    let state = w.hidden().state.clone();
    drop(w.hidden.take());
    waiting.wake(&w.d, "db");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!w.running("api"));
    (w, waiting, state)
}

/// The daemon goes twice in a row, and the app's start falls between: the next daemon has it started all the same, at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_that_fell_between_two_daemons_is_tried_again() {
    let (mut w, waiting, state) = failed_in_the_gap(46).await;
    w.hidden = Some(StandIn::with(&socket(&w.dir), state));
    waiting.settle(&w.d).await;
    w.until("api runs", || w.running("api")).await;
    w.end().await;
}

/// It cannot be started here, and by the time the apps are stopped another project has one there: it is only found, and they
/// start again all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_is_found_after_a_failed_start_brings_the_apps_back() {
    let mut w = world(50, |_| {});
    w.wake("slow").await.unwrap();
    let state = w.hidden().state.clone();
    drop(w.hidden.take());
    // The start fails at once, and what is stopped then takes two seconds to end.
    let ending = || !w.running("slow");
    w.until("it is being stopped", ending).await;
    w.hidden = Some(StandIn::with(&socket(&w.dir), state));
    w.until("slow runs again", || w.running("slow")).await;
    w.end().await;
}

/// The same with nobody to say that the next one is there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_that_failed_is_tried_again_after_a_pause() {
    let (mut w, _waiting, state) = failed_in_the_gap(47).await;
    w.hidden = Some(StandIn::with(&socket(&w.dir), state));
    w.until("api runs", || w.running("api")).await;
    w.end().await;
}

/// What a person turned off meanwhile stays so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_was_turned_off_is_not_started_again() {
    let (mut w, waiting, state) = failed_in_the_gap(48).await;
    w.d.engine().set_off("api", true).await.unwrap();
    assert!(!waiting.any(&w.d));
    w.hidden = Some(StandIn::with(&socket(&w.dir), state));
    waiting.settle(&w.d).await;
    tokio::time::sleep(A_WHILE).await;
    assert!(!w.running("api"));
    w.end().await;
}

/// Other settings stay other settings until somebody changes a file: it is asked once, and at the next start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_refused_for_its_settings_is_not_tried_for_ever() {
    let w = world(49, |_| {});
    let waiting = stopped(&w, &["api"]).await;
    {
        let mut now = w.hidden().now();
        (now.forgot, now.differs) = (true, true);
        now.asked.clear();
    }
    waiting.wake(&w.d, "db");
    let asked = || {
        let now = w.hidden().now();
        let joins = now.asked.iter().filter(|a| *a == "share.join settings");
        joins.count()
    };
    w.until("it was asked for", || asked() > 0).await;
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(asked(), 1);
    assert!(!w.running("api"));
    w.hidden().now().differs = false;
    w.wake("api").await.unwrap();
    w.end().await;
}
