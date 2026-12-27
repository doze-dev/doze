//! Apps that were stopped for want of a shared container, against a stand-in for the daemon that runs it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use crate::Daemon;
use crate::share::moved::Waiting;
use crate::share::stand_in::{NAME, StandIn, State};
use crate::share::using::tests::*;
use doze_control::{Op, Request, fault};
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
    let waiting = w.d.inner.waiting.clone();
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

/// The task in between failed for want of the container a moment ago, and is not started for another's sake so soon: the app
/// is not kept down by that.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_it_needs_and_failed_for_the_same_want_is_started_too() {
    let w = both(56);
    let waiting = Arc::new(Waiting::default());
    unready(&w, CACHE, "");
    w.d.engine().wake("fill", Cause::Command).await.unwrap_err();
    waiting.stopped.keep(&w.d, 0, vec!["page".into()]);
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
    waiting.another();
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

/// `sleep` or `down` of `name`, as a person asks for it: of all when it is empty.
async fn put_to_sleep(w: &World, op: Op, name: &str) {
    let ask = Request {
        db: name.into(),
        ..Request::op(op)
    };
    let done = crate::unary::answer(&w.d, &ask).await;
    assert!(done.ok, "{done:?}");
}

/// What a person puts to sleep while it waits stays asleep when the container is back, and nothing is started for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_a_person_put_to_sleep_waits_no_more() {
    let asked = [
        (57, Op::Sleep, "api"),
        (58, Op::Down, "api"),
        (59, Op::Sleep, ""),
        (60, Op::Down, ""),
    ];
    for (n, op, name) in asked {
        let w = both(n);
        let waiting = stopped(&w, &["api", "job"]).await;
        unready(&w, NAME, "");
        unready(&w, CACHE, "");
        waiting.settle(&w.d).await;
        let tried = || readied(&w, CACHE) >= 2;
        w.until("both were tried", tried).await;
        put_to_sleep(&w, op, name).await;
        assert_eq!(waiting.any(&w.d), !name.is_empty(), "{op:?} {name}");
        w.hidden().now().unready.clear();
        if name.is_empty() {
            tokio::time::sleep(2 * A_WHILE).await;
        } else {
            w.until("job runs", || w.running("job")).await;
            tokio::time::sleep(A_WHILE).await;
        }
        assert_eq!(w.running("job"), !name.is_empty(), "{op:?} {name}");
        assert!(!w.running("api"), "{op:?} {name}");
        w.end().await;
    }
}

/// The same for one whose start is being tried, and has only asked where the containers are.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_put_to_sleep_in_the_middle_of_a_try_is_not_started() {
    let w = both(61);
    let waiting = stopped(&w, &["api"]).await;
    w.hidden().now().joins_in = Duration::from_millis(500);
    waiting.wake(&w.d, "db");
    tokio::time::sleep(Duration::from_millis(200)).await;
    put_to_sleep(&w, Op::Sleep, "api").await;
    tokio::time::sleep(A_WHILE).await;
    assert!(!w.running("api") && readied(&w, NAME) == 0);
    w.end().await;
}

/// The same for one that is just being stopped for want of the container, which takes two seconds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_put_to_sleep_while_it_is_stopped_does_not_come_back() {
    let mut w = world(62, |_| {});
    w.watch.shutdown().await;
    w.wake("slow").await.unwrap();
    let up = w.dir.join("slow-is-up");
    w.until("slow listens for the signal", || up.exists()).await;
    let waiting = w.d.inner.waiting.clone();
    let goes = tokio::spawn({
        let (waiting, d) = (waiting.clone(), w.d.clone());
        async move { waiting.absent(&d, "it is gone").await }
    });
    w.until("it is being stopped", || !w.running("slow")).await;
    put_to_sleep(&w, Op::Sleep, "slow").await;
    goes.await.unwrap();
    assert!(!waiting.any(&w.d));
    waiting.settle(&w.d).await;
    tokio::time::sleep(A_WHILE).await;
    assert!(!w.running("slow"));
    w.end().await;
}

/// It was said to be stopped until the container is back, which it then is at another address: that is corrected, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_will_not_come_back_is_said_to_stay_stopped() {
    let w = both(63);
    let waiting = stopped(&w, &["api", "job"]).await;
    let share = &w.d.inner.uses["db"];
    let said = waiting.gives_up(&w.d, share, "it is elsewhere").await;
    assert_eq!(said, "it is elsewhere. api was stopped and stays stopped");
    assert!(waiting.any(&w.d), "job does not use it");
    assert_eq!(waiting.gives_up(&w.d, share, "again").await, "");
    w.end().await;
}

/// One container stays refused for as long as the test runs. The next daemon has the other one, and the app that waits for
/// that alone is started at once, however long its pause has grown.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_next_daemon_is_asked_at_once_while_another_container_is_refused() {
    let mut w = both(64);
    w.wake("job").await.unwrap();
    let hidden = joins(&w.dir).hidden().clone();
    let cfg = tokio::task::block_in_place(|| read_as(&w.dir, &joins(&w.dir), &hcl(true)));
    w.watch = watched(&w.d, hidden, told(&w.dir, &cfg));
    w.until("it is connected", || w.hidden().now().streams == 1)
        .await;
    {
        let mut now = w.hidden().now();
        now.refuses = "another program has its port".into();
        now.only = Some(NAME.into());
        now.readied.clear();
    }
    unready(&w, CACHE, "");
    w.d.inner.waiting.absent(&w.d, "it is gone").await;
    let mute = w.goes_mute();
    w.answers(&mute);
    // Its lock, for the next one.
    drop(mute);
    // After 2, 4 and 8 seconds; the next is after 16.
    for _ in 0..3 {
        w.until("it was tried again", || readied(&w, CACHE) >= 2)
            .await;
        w.hidden().now().readied.remove(0);
    }
    let mute = w.goes_mute();
    mute.state.lock().unwrap().unready.clear();
    w.answers(&mute);
    let there = std::time::Instant::now();
    w.until("job runs", || w.running("job")).await;
    assert!(there.elapsed() < Duration::from_secs(8));
    w.end().await;
}
