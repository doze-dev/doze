//! A blocked start (something outside doze that an instance needs is missing: the containers engine uninstalled on
//! purpose) as a state table: it is failed with the reason, but it is never one more failure in a row, so it never
//! brakes, however often it is asked; an automatic wake inside the recheck is answered with the reason; a person's
//! wake looks again at once; once unblocked, a start goes ahead and its failures count from where they were.

mod common;

use common::*;
use doze_engine::lifecycle::{BLOCKED_RECHECK, Now};
use doze_engine::machine::{Decision, Effect, Machine};
use doze_engine::restart::Restart;
use doze_engine::stack::BoxFuture;
use doze_engine::{Cause, Engine, Error, PlanCtx, Planned, Planner, Service, State};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

const WHY: &str = "the containers engine is uninstalled (removed on 2026-12-11): `doze containers install` puts it back";

fn why() -> Error {
    Error::Failed(WHY.into())
}

fn machine() -> Machine {
    let mut m = Machine::new(["search".to_string()], "doze.hcl", None);
    m.set_start_budget("search", Restart::default());
    m
}

/// A wake for `cause` at `now`, and, when it starts, that start blocked.
fn block_once(m: &mut Machine, cause: Cause, now: Now) -> (Decision, Vec<Effect>) {
    let (d, _) = m.wake_at("search", cause, now);
    let fx = match d {
        Decision::Start(boot) => m.boot_blocked("search", boot, &why(), now),
        _ => Vec::new(),
    };
    (d, fx)
}

fn journalled_failures(fx: &[Effect]) -> usize {
    fx.iter()
        .filter(|f| matches!(f, Effect::Journal(e) if e.detail == WHY))
        .count()
}

#[test]
fn a_blocked_start_never_counts_and_never_brakes() {
    let mut m = machine();
    let mut now = Now::current();
    let mut said = 0;
    // Far more than the budget (5), every one a fresh start once the recheck has passed.
    for _ in 0..20 {
        let (d, fx) = block_once(&mut m, Cause::Connection, now);
        assert!(matches!(d, Decision::Start(_)), "{d:?}");
        said += journalled_failures(&fx);
        let v = m.table().get("search", now).unwrap_or_default();
        assert_eq!(v.state, State::Failed);
        assert_eq!(v.last_error, WHY);
        assert_eq!(v.restart_count, 0, "not one more in a row");
        assert!(!v.gave_up(), "never braked");
        assert!(!m.table().braked("search"));
        now = now.after(BLOCKED_RECHECK);
    }
    assert_eq!(said, 1, "the journal says it once while the words stay");
}

#[test]
fn inside_the_recheck_an_automatic_wake_hears_why_and_a_person_looks_again() {
    let causes = [
        (Cause::Connection, false),
        (Cause::Dependency("api".into()), false),
        (Cause::Command, true),
        (Cause::Watch("src".into()), true),
    ];
    for (cause, deliberate) in causes {
        let mut m = machine();
        let now = Now::current();
        let _ = block_once(&mut m, Cause::Connection, now);
        let soon = now.after(BLOCKED_RECHECK - Duration::from_millis(1));
        let d = m.wake_at("search", cause.clone(), soon).0;
        match (&d, deliberate) {
            (Decision::Start(boot), true) => {
                let _ = m.boot_blocked("search", *boot, &why(), soon);
            }
            (Decision::Refuse(Error::Failed(why)), false) => {
                assert!(why.contains(WHY), "{cause:?}: {why}");
                assert!(why.contains("doze restart search"), "{why}");
            }
            _ => panic!("{cause:?}: {d:?}"),
        }
        // After the recheck, every cause looks again.
        let later = m
            .wake_at("search", cause.clone(), soon.after(BLOCKED_RECHECK))
            .0;
        assert!(matches!(later, Decision::Start(_)), "{cause:?}: {later:?}");
    }
}

#[test]
fn blocked_inside_a_streak_keeps_the_count_where_it_was() {
    let mut m = machine();
    let now = Now::current();
    let (d, _) = m.wake_at("search", Cause::Command, now);
    let Decision::Start(boot) = d else {
        panic!("{d:?}")
    };
    let _ = m.boot_failed("search", boot, "pull failed", Duration::ZERO, now);
    assert_eq!(
        m.table()
            .get("search", now)
            .unwrap_or_default()
            .restart_count,
        1
    );
    let now = now.after(Duration::from_secs(1));
    let _ = block_once(&mut m, Cause::Command, now);
    let v = m.table().get("search", now).unwrap_or_default();
    assert_eq!((v.restart_count, v.last_error.as_str()), (1, WHY));
    // Unblocked, the next real failure is the second in the row, not a seventh.
    let now = now.after(BLOCKED_RECHECK);
    let (d, _) = m.wake_at("search", Cause::Command, now);
    let Decision::Start(boot) = d else {
        panic!("{d:?}")
    };
    let _ = m.boot_failed("search", boot, "pull failed", Duration::ZERO, now);
    assert_eq!(
        m.table()
            .get("search", now)
            .unwrap_or_default()
            .restart_count,
        2
    );
}

#[test]
fn asking_twice_changes_nothing_more() {
    let mut m = machine();
    let now = Now::current();
    let (d, _) = m.wake_at("search", Cause::Command, now);
    let Decision::Start(boot) = d else {
        panic!("{d:?}")
    };
    let first = m.boot_blocked("search", boot, &why(), now);
    let before = m.table().get("search", now);
    let again = m.boot_blocked("search", boot, &why(), now);
    assert_eq!(journalled_failures(&first), 1);
    assert!(
        again.is_empty(),
        "a start already ended is not ended twice: {again:?}"
    );
    assert_eq!(m.table().get("search", now), before);
}

/// A planner whose `blocked` can be switched, counting the plans it was asked for.
#[derive(Debug, Default)]
struct Switch {
    blocked: AtomicBool,
    plans: AtomicU32,
}

impl Planner for Switch {
    fn plan<'a>(&'a self, _ctx: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        self.plans.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err("the engine refused the image".to_string()) })
    }

    fn blocked(&self) -> Option<String> {
        self.blocked.load(Ordering::SeqCst).then(|| WHY.to_string())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_engine_never_plans_a_blocked_instance_nor_wakes_its_needs() {
    let d = Dir::new("blocked");
    let search = Arc::new(Switch::default());
    search.blocked.store(true, Ordering::SeqCst);
    let db = Arc::new(Switch::default());
    let e = Engine::builder("t", d.path())
        .service(Service::planned("search", search.clone()).needs("db"))
        .service(Service::planned("db", db.clone()))
        .build()
        .unwrap();
    for _ in 0..8 {
        let err = e.wake("search", Cause::Command).await.unwrap_err();
        assert_eq!(err.to_string(), WHY);
    }
    let v = e.get("search").unwrap();
    assert_eq!((v.state, v.restart_count), (State::Failed, 0));
    assert_eq!(v.last_error, WHY);
    assert_eq!(search.plans.load(Ordering::SeqCst), 0, "never planned");
    assert_eq!(db.plans.load(Ordering::SeqCst), 0, "its need was not woken");
    // Installed again: the next wake goes ahead (its need first), and a real failure counts from one.
    search.blocked.store(false, Ordering::SeqCst);
    let err = e.wake("search", Cause::Command).await.unwrap_err();
    assert!(
        err.to_string().contains("booting dependency \"db\""),
        "{err}"
    );
    assert_eq!(db.plans.load(Ordering::SeqCst), 1);
    assert_eq!(e.get("search").unwrap().restart_count, 1);
    e.shutdown().await;
}
