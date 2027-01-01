//! What a stack uses and does not run (`Kind::Outside`): asked for before each start of what needs it, and never held,
//! recorded or shown as this stack's.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

mod common;

use common::*;
use doze_engine::lifecycle::BLOCKED_RECHECK;
use doze_engine::outside::{Outside, Ready, Unready};
use doze_engine::stack::BoxFuture;
use doze_engine::tasks::TaskSpec;
use doze_engine::{Cause, Endpoint, Engine, Error, Service, When};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// A shared database's stand-in: how often it was asked, and what it answers.
#[derive(Debug, Default)]
struct Elsewhere {
    asked: AtomicUsize,
    given_up: AtomicUsize,
    fails: Mutex<Option<String>>,
    never: AtomicBool,
    /// Which data is there, and what is known of it while it sleeps.
    data: Mutex<(String, String)>,
    /// It is awake in the middle of its first start.
    at_work: Mutex<Option<String>>,
}

impl Elsewhere {
    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
    fn has(&self, data: &str, known: &str) {
        let mut now = self.data.lock().unwrap_or_else(PoisonError::into_inner);
        *now = (data.into(), known.into());
    }
    fn fail(&self, why: Option<&str>) {
        let mut fails = self.fails.lock().unwrap_or_else(PoisonError::into_inner);
        *fails = why.map(str::to_owned);
    }
}

struct GivenUp<'a>(&'a Elsewhere);

impl Drop for GivenUp<'_> {
    fn drop(&mut self) {
        self.0.given_up.fetch_add(1, Ordering::SeqCst);
    }
}

impl Outside for Elsewhere {
    fn ready(&self) -> BoxFuture<'_, Result<Ready, Unready>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {
            if self.never.load(Ordering::SeqCst) {
                let _told = GivenUp(self);
                std::future::pending::<()>().await;
            }
            let fails = self.fails.lock().unwrap_or_else(PoisonError::into_inner);
            match fails.clone() {
                Some(why) => Err(Unready { why, lasts: false }),
                None => Ok(Ready {
                    endpoint: self.endpoint(),
                    data: {
                        let mut data = self.data.lock().unwrap_or_else(PoisonError::into_inner);
                        data.1 = data.0.clone();
                        data.0.clone()
                    },
                    at_work: self
                        .at_work
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .clone(),
                }),
            }
        })
    }
    fn data(&self) -> BoxFuture<'_, Result<String, String>> {
        let data = self.data.lock().unwrap_or_else(PoisonError::into_inner);
        let known = data.1.clone();
        Box::pin(async { Ok(known) })
    }
    fn endpoint(&self) -> Endpoint {
        Endpoint {
            backend: "127.0.0.1:5432".into(),
        }
    }
    fn not_ours(&self) -> String {
        "db is shared between projects".into()
    }
}

fn stack(d: &Dir, db: &Arc<Elsewhere>, when: When) -> Engine {
    Engine::builder("t", d.path())
        .service(Service::outside("db", db.clone()))
        .service(
            Service::task(
                "migrate",
                TaskSpec::new(run(&["append", &d.file("ran").to_string_lossy()]), d.path()),
            )
            .needs("db"),
        )
        .service(
            svc("api", listener(d, 0))
                .needs_when("db", when)
                .needs("migrate"),
        )
        .build()
        .unwrap()
}

/// It is asked for at every start of what needs it, not once: it may have gone to sleep, or away, since the last. It is in
/// no snapshot, holds nothing awake, and leaves no folder or pid record.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_is_asked_for_at_each_start_and_never_kept() {
    let d = Dir::new("outside");
    let db = Arc::new(Elsewhere::default());
    db.has("one", "");
    let e = stack(&d, &db, When::Healthy);
    e.wake("api", Cause::Command).await.unwrap();
    assert_eq!(db.asked(), 2, "by the task and by the app");
    e.stop("api", Cause::Command).await.unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    assert_eq!(db.asked(), 3, "again at the next start");
    assert_eq!(lines(&d.file("ran")), 1, "the task had nothing to do");

    let names: Vec<String> = e.snapshot().into_iter().map(|i| i.name).collect();
    assert_eq!(names, ["api", "migrate"]);
    assert!(e.get("db").is_none(), "it has no state here");
    assert!(e.holders("db").is_empty());
    assert!(!e.stack().cluster_dir("db").exists());
    e.shutdown().await;
    assert!(!e.stack().run_dir().join("db").exists());
}

/// It is awake in the middle of its first start: what needs it, a task too, is started after that, and says meanwhile what it
/// waits for. What needs it only to have started does not wait.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_at_work_on_its_first_start_is_waited_for() {
    let d = Dir::new("outsidework");
    let db = Arc::new(Elsewhere::default());
    let at_work = |why: Option<&str>| {
        *db.at_work.lock().unwrap() = why.map(str::to_owned);
    };
    at_work(Some("db may be at work"));
    let e = stack(&d, &db, When::Healthy);
    let api = {
        let e = e.clone();
        tokio::spawn(async move { e.wake("api", Cause::Command).await })
    };
    let said = || e.doing("api").map(|d| d.said) == Some("db may be at work".into());
    assert!(eventually(Duration::from_secs(5), said).await);
    // Longer than between two looks.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(said(), "it is said for as long as it lasts");
    assert!(!api.is_finished());
    assert_eq!((lines(&d.file("ran")), lines(&d.file("starts"))), (0, 0));
    at_work(None);
    api.await.unwrap().unwrap();
    assert_eq!(lines(&d.file("ran")), 1);
    assert!(e.doing("api").is_none());
    e.shutdown().await;

    let early = Dir::new("outsideearly");
    at_work(Some("db may be at work"));
    let e = Engine::builder("t", early.path())
        .service(Service::outside("db", db.clone()))
        .service(svc("api", listener(&early, 0)).needs_when("db", When::Started))
        .build()
        .unwrap();
    let woken = tokio::time::timeout(Duration::from_secs(5), e.wake("api", Cause::Command));
    woken.await.unwrap().unwrap();
    // It fails meanwhile: so does the start.
    e.shutdown().await;
    let e = stack(&d, &db, When::Healthy);
    db.has("two", "");
    let api = {
        let e = e.clone();
        tokio::spawn(async move { e.wake("api", Cause::Command).await })
    };
    let said = || e.doing("api").is_some();
    assert!(eventually(Duration::from_secs(5), said).await);
    db.fail(Some("it ended"));
    assert!(api.await.unwrap().is_err());
    e.shutdown().await;
}

/// Its failure is the start's, with its words, and the next start asks again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn its_failure_is_the_starts_and_is_not_remembered() {
    let d = Dir::new("outsidefail");
    let db = Arc::new(Elsewhere::default());
    let e = stack(&d, &db, When::Healthy);
    db.fail(Some("the shared daemon is not running"));
    let err = e.wake("api", Cause::Command).await.unwrap_err().to_string();
    assert!(err.contains("the shared daemon is not running"), "{err}");
    assert_eq!(
        lines(&d.file("starts")),
        0,
        "nothing was started without it"
    );
    assert_eq!(lines(&d.file("ran")), 0);
    db.fail(None);
    e.wake("api", Cause::Command).await.unwrap();
    e.shutdown().await;
}

/// Whoever asked for the start is told that this was the reason, and which one it was, through whatever is between.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_that_fails_for_want_of_it_says_so_through_what_is_between() {
    let d = Dir::new("outsidewhy");
    let db = Arc::new(Elsewhere::default());
    let e = Engine::builder("t", d.path())
        .service(Service::outside("db", db.clone()))
        .service(Service::outside("logs", db.clone()))
        .service(
            Service::task("migrate", TaskSpec::new(run(&["append", "ran"]), d.path())).needs("db"),
        )
        .service(svc("worker", listener(&d, 0)).needs("migrate"))
        .service(
            svc("api", listener(&d, 1))
                .needs("worker")
                .needs_when("logs", When::Lazy),
        )
        .build()
        .unwrap();
    assert_eq!(
        e.stack().leans_on("api"),
        ["db", "migrate", "worker", "logs"]
    );
    db.fail(Some("no"));
    let Err(Error::Outside(w)) = e.wake("api", Cause::Command).await else {
        panic!("it is said as another failure");
    };
    assert_eq!((w.need.as_str(), w.lasts), ("db", false));
    assert!(
        w.why.contains("worker") && w.why.ends_with("no"),
        "{}",
        w.why
    );
    assert_eq!(e.times_ready("worker"), 0);
    db.fail(None);
    // It failed too, and is not started for another's sake at once.
    e.wake("migrate", Cause::Command).await.unwrap();
    e.wake("worker", Cause::Command).await.unwrap();
    assert_eq!(e.times_ready("worker"), 1);
    e.shutdown().await;
}

/// However often it is asked for meanwhile, nothing of this stack has failed: neither the app, nor what is between, nor
/// who comes while that is held back. So nothing has to be let go by hand once it is there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_that_fails_for_want_of_it_is_no_failure_in_a_row() {
    let d = Dir::new("outsidebrake");
    let db = Arc::new(Elsewhere::default());
    let e = Engine::builder("t", d.path())
        .service(Service::outside("db", db.clone()))
        .service(
            Service::task("migrate", TaskSpec::new(run(&["append", "ran"]), d.path())).needs("db"),
        )
        .service(svc("api", listener(&d, 0)).needs("db"))
        .service(svc("page", listener(&d, 1)).needs("migrate"))
        .build()
        .unwrap();
    db.fail(Some("no"));
    for _ in 0..8 {
        for name in ["api", "migrate"] {
            e.wake(name, Cause::Command).await.unwrap_err();
        }
    }
    let held = e.wake("page", Cause::Connection).await;
    let Err(Error::Outside(w)) = held else {
        panic!("it is said as a failure of what is between: {held:?}");
    };
    assert_eq!(w.need, "db");
    assert!(w.why.contains("the next try is in"), "{}", w.why);
    for name in ["api", "migrate", "page"] {
        assert_eq!(e.get(name).unwrap().restart_count, 0, "{name}");
    }
    db.fail(None);
    for name in ["api", "page"] {
        let there = Instant::now();
        while let Err(why) = e.wake(name, Cause::Connection).await {
            assert!(there.elapsed() < 3 * BLOCKED_RECHECK, "{name}: {why}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    e.shutdown().await;
}

/// It comes before the tasks, whatever the order they are written in: a task that needs nothing itself may still be
/// about it, and an app is not made to wait for a build when its database cannot be had.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_is_asked_for_before_anything_else_is_woken() {
    let d = Dir::new("outsidefirst");
    let db = Arc::new(Elsewhere::default());
    let build = TaskSpec::new(
        run(&["append", &d.file("built").to_string_lossy()]),
        d.path(),
    );
    let e = Engine::builder("t", d.path())
        .service(Service::task("build", build))
        .service(Service::outside("db", db.clone()))
        .service(svc("api", listener(&d, 0)).needs("build").needs("db"))
        .build()
        .unwrap();
    db.fail(Some("no"));
    e.wake("api", Cause::Command).await.unwrap_err();
    assert_eq!(lines(&d.file("built")), 0);
    e.shutdown().await;
}

/// A start that is stopped while it waits for it stops waiting.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_start_gives_up_waiting_for_it() {
    let d = Dir::new("outsidestop");
    let db = Arc::new(Elsewhere::default());
    db.never.store(true, Ordering::SeqCst);
    let e = stack(&d, &db, When::Healthy);
    let waking = tokio::spawn({
        let e = e.clone();
        async move { e.wake("api", Cause::Command).await }
    });
    assert!(eventually(Duration::from_secs(10), || db.asked() == 1).await);
    e.stop("api", Cause::Command).await.unwrap();
    assert!(waking.await.unwrap().is_err());
    assert_eq!(db.given_up.load(Ordering::SeqCst), 1);
    e.shutdown().await;
}

/// `lazy`: its address is wired and it is not asked for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lazy_need_is_wired_and_not_asked_for() {
    let d = Dir::new("outsidelazy");
    let db = Arc::new(Elsewhere::default());
    let e = Engine::builder("t", d.path())
        .service(Service::outside("db", db.clone()))
        .service(svc("api", listener(&d, 0)).needs_when("db", When::Lazy))
        .build()
        .unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    assert_eq!(db.asked(), 0);
    e.shutdown().await;
}

/// A wake of it by name asks for it. A verb only its own stack has is refused with its words, and touches nothing; a
/// client connection counted by mistake makes no state for it either.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_verbs_of_this_stack_do_not_reach_it() {
    let d = Dir::new("outsideverbs");
    let db = Arc::new(Elsewhere::default());
    let e = stack(&d, &db, When::Healthy);
    let at = e.wake("db", Cause::Command).await.unwrap();
    assert_eq!(at.backend, "127.0.0.1:5432");
    let words = "db is shared between projects";
    assert_eq!(
        e.stop("db", Cause::Command).await.unwrap_err().to_string(),
        words
    );
    assert_eq!(e.set_off("db", true).await.unwrap_err().to_string(), words);
    assert_eq!(e.toggle_pin("db").unwrap_err().to_string(), words);
    assert!(e.hold("db").is_none());
    assert!(e.get("db").is_none());
    e.shutdown().await;
}

/// One is added to a running stack and removed from it, refused while something needs it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_is_added_and_removed_while_the_stack_runs() {
    let d = Dir::new("outsidelive");
    let e = Engine::builder("t", d.path()).build().unwrap();
    let db = Arc::new(Elsewhere::default());
    e.add(Service::outside("db", db.clone())).unwrap();
    e.add(svc("api", listener(&d, 0)).needs("db")).unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    assert_eq!(db.asked(), 1);
    assert!(e.remove("db").await.is_err(), "api needs it");
    e.remove("api").await.unwrap();
    e.remove("db").await.unwrap();
    assert!(e.stack().service("db").is_none());
    e.shutdown().await;
}

/// A task that is done runs again when the data it ran against is gone, once for each new data, and says why. What is
/// known without waking anything is enough to leave it alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_done_task_runs_again_when_its_data_is_new() {
    let d = Dir::new("outsidedata");
    let db = Arc::new(Elsewhere::default());
    db.has("one", "one");
    let e = stack(&d, &db, When::Healthy);
    let ran = || lines(&d.file("ran"));
    e.wake("migrate", Cause::Command).await.unwrap();
    assert_eq!((ran(), db.asked()), (1, 1));
    assert_eq!(e.task_record("migrate").unwrap().data["db"], "one");
    e.wake("migrate", Cause::Command).await.unwrap();
    assert_eq!((ran(), db.asked()), (1, 1), "nothing was woken to know");

    // Reset: this side is told of the new data at once.
    db.has("two", "two");
    e.wake("migrate", Cause::Command).await.unwrap();
    assert_eq!(ran(), 2);
    let r = e.task_record("migrate").unwrap();
    assert_eq!(
        (r.why.as_str(), r.data["db"].as_str()),
        ("db's data is new", "two")
    );

    // A volume deleted by hand: only a wake finds out, and the app's own need of it is asked first.
    db.has("three", "two");
    e.wake("api", Cause::Command).await.unwrap();
    assert_eq!(ran(), 3);
    assert_eq!(
        e.task_record("migrate").unwrap().why,
        "db's data is new (needed by api)"
    );
    e.shutdown().await;
}

/// Which data it has cannot be told for a while, and then it is the same: the migration has run in that data, so it does
/// not run again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_done_task_is_left_alone_when_its_data_turns_out_to_be_the_same() {
    let d = Dir::new("outsidesame");
    let db = Arc::new(Elsewhere::default());
    db.has("one", "one");
    let e = stack(&d, &db, When::Healthy);
    e.wake("migrate", Cause::Command).await.unwrap();
    db.has("one", "");
    e.wake("migrate", Cause::Command).await.unwrap();
    assert_eq!(
        (lines(&d.file("ran")), db.asked()),
        (1, 2),
        "asked, to be sure"
    );
    db.has("one", "");
    db.fail(Some("not now"));
    let err = e.wake("migrate", Cause::Command).await.unwrap_err();
    assert!(err.to_string().contains("not now"), "{err}");
    let r = e.task_record("migrate").unwrap();
    assert_eq!(r.result, "done", "what it did stands");
    e.shutdown().await;
}

/// A record from before the need was another daemon's (the stack ran the database itself): that was other data.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_that_ran_against_the_stacks_own_data_runs_again() {
    let d = Dir::new("outsideown");
    let db = Arc::new(Elsewhere::default());
    db.has("one", "one");
    let e = stack(&d, &db, When::Healthy);
    let done = doze_engine::applied::TaskRecord {
        result: "done".into(),
        ..Default::default()
    };
    e.set_task_record("migrate", Some(done));
    e.wake("migrate", Cause::Command).await.unwrap();
    assert_eq!(lines(&d.file("ran")), 1);
    e.shutdown().await;
}

/// What a reset of it stops: what needs it, also through tasks, however many there are in between; not what only needs one
/// of those apps.
#[tokio::test]
async fn its_users_are_found_through_the_tasks() {
    let d = Dir::new("outsideusers");
    let task = |n: &str| Service::task(n, TaskSpec::new(["x"], d.path()));
    let e = Engine::builder("t", d.path())
        .service(svc("late", listener(&d, 0)).needs("seed"))
        .service(Service::outside("db", Arc::new(Elsewhere::default())))
        .service(svc("api", listener(&d, 0)).needs_when("db", When::Lazy))
        .service(svc("web", listener(&d, 0)).needs("api"))
        .service(task("seed").needs("migrate"))
        .service(task("migrate").needs("db"))
        .service(task("build"))
        .service(svc("site", listener(&d, 0)).needs("build"))
        .build()
        .unwrap();
    assert_eq!(e.stack().users_of("db"), ["late", "api", "seed", "migrate"]);
    assert!(e.stack().users_of("site").is_empty());
}

/// `seed` reaches the database only through `migrate`, and `site` needs only `seed`: both tasks ran against that data, so
/// both run again when it is new, in their order, and neither when it is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_behind_a_task_runs_again_when_the_data_is_new() {
    for direct in [true, false] {
        let d = Dir::new(if direct { "behindd" } else { "behindi" });
        let db = Arc::new(Elsewhere::default());
        db.has("one", "one");
        let task = |n: &str| {
            let f = d.file(n).to_string_lossy().into_owned();
            Service::task(n, TaskSpec::new(run(&["append", &f]), d.path()))
        };
        let site = svc("site", listener(&d, 0)).needs("seed");
        let site = if direct { site.needs("db") } else { site };
        let e = Engine::builder("t", d.path())
            .service(Service::outside("db", db.clone()))
            .service(task("migrate").needs("db"))
            .service(task("seed").needs("migrate"))
            .service(site)
            .build()
            .unwrap();
        let ran = || (lines(&d.file("migrate")), lines(&d.file("seed")));
        for (data, want) in [
            ("one", (1, 1)),
            ("one", (1, 1)),
            ("two", (2, 2)),
            ("two", (2, 2)),
        ] {
            db.has(data, data);
            e.wake("site", Cause::Command).await.unwrap();
            assert_eq!(
                ran(),
                want,
                "{data}, the app needs the database itself: {direct}"
            );
            e.stop("site", Cause::Command).await.unwrap();
        }
        e.shutdown().await;
    }
}

/// Its first start has no end that is known, so whoever waits for it is let go by a stop, a task as well as an app.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_ends_the_wait_for_one_at_work_on_its_first_start() {
    let d = Dir::new("outsidestop");
    let db = Arc::new(Elsewhere::default());
    *db.at_work.lock().unwrap() = Some("db may be at work".into());
    let e = stack(&d, &db, When::Healthy);
    for name in ["api", "migrate"] {
        let start = {
            let e = e.clone();
            tokio::spawn(async move { e.wake(name, Cause::Command).await })
        };
        let waits = || e.doing(name).is_some();
        assert!(eventually(Duration::from_secs(5), waits).await, "{name}");
        let stopped = tokio::time::timeout(Duration::from_secs(5), e.stop(name, Cause::Command));
        stopped.await.unwrap().unwrap();
        let start = tokio::time::timeout(Duration::from_secs(5), start);
        assert!(start.await.unwrap().unwrap().is_err(), "{name}");
        assert!(e.doing(name).is_none(), "{name}");
        let asked = db.asked();
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(db.asked(), asked, "{name}: it is asked no more");
    }
    assert_eq!((lines(&d.file("ran")), lines(&d.file("starts"))), (0, 0));
    e.shutdown().await;
}
