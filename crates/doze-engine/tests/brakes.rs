//! The failure brakes as a state table (the no-quirks rule): every wake cause against every place in a failure streak
//! (none, waiting out a failed start's backoff, braked), the backoff's steps, what lets go and what does not, and that
//! asking twice changes nothing the first ask did not.

use doze_engine::lifecycle::{BRAKED, Now};
use doze_engine::machine::{Decision, Effect, Machine};
use doze_engine::restart::{MAX_BACKOFF, Restart, STREAK_GAP};
use doze_engine::{Cause, Error, State};
use std::time::Duration;

const BIND: &str = "mailpit not ready: exited during startup\nlisten tcp 127.0.0.1:8025: bind: address already in use";

fn machine() -> Machine {
    let mut m = Machine::new(["mail".to_string()], "doze.hcl", None);
    m.set_start_budget("mail", budget());
    m
}

fn budget() -> Restart {
    Restart::default()
}

/// A wake of `mail` for `cause` at `now`, and, when it starts, that start failing as a port clash does.
fn fail_once(m: &mut Machine, cause: Cause, now: Now) -> (Decision, Vec<Effect>) {
    let (d, _) = m.wake_at("mail", cause, now);
    let fx = match d {
        Decision::Start(boot) => m.boot_failed("mail", boot, BIND, Duration::ZERO, now),
        _ => Vec::new(),
    };
    (d, fx)
}

/// Fails `n` starts in a row, each after the last one's backoff.
fn streak(m: &mut Machine, n: u32, mut now: Now) -> Now {
    for _ in 0..n {
        let (d, _) = fail_once(m, Cause::Connection, now);
        assert!(matches!(d, Decision::Start(_)), "{d:?}");
        now = now.after(MAX_BACKOFF);
    }
    now
}

fn refused(d: &Decision) -> Option<String> {
    match d {
        Decision::Refuse(Error::Failed(why)) => Some(why.clone()),
        _ => None,
    }
}

#[test]
fn failed_starts_back_off_then_brake() {
    let mut m = machine();
    let mut now = Now::current();
    // 1 s, 2 s, 4 s, 8 s, 16 s between automatic tries; the sixth failure in a row brakes it.
    for (attempt, wait) in [1u64, 2, 4, 8, 16].into_iter().enumerate() {
        let (d, _) = fail_once(&mut m, Cause::Connection, now);
        assert!(matches!(d, Decision::Start(_)), "try {attempt}: {d:?}");
        let v = m.table().get("mail", now).unwrap_or_default();
        assert_eq!(v.state, State::Failed);
        assert_eq!((v.restart_count, v.restart_max), (attempt as u32 + 1, 5));
        let early = m
            .wake_at(
                "mail",
                Cause::Connection,
                now.after(Duration::from_millis(wait * 1000 - 1)),
            )
            .0;
        let why = refused(&early).unwrap_or_default();
        assert!(
            why.contains("the next try is in") && why.contains("doze restart mail"),
            "{why}"
        );
        assert!(
            why.ends_with("mailpit not ready: exited during startup"),
            "the cause, once: {why}"
        );
        now = now.after(Duration::from_secs(wait));
    }
    let (d, fx) = fail_once(&mut m, Cause::Connection, now);
    assert!(matches!(d, Decision::Start(_)));
    assert!(
        fx.iter()
            .any(|f| matches!(f, Effect::Journal(e) if e.detail == "after 6 failed starts")),
        "the journal says it gave up: {fx:?}"
    );
    let v = m.table().get("mail", now).unwrap_or_default();
    assert_eq!(v.state, State::Failed);
    assert!(v.gave_up(), "{v:?}");
    let first = v.last_error.lines().next().unwrap_or_default();
    assert_eq!(
        first,
        format!(
            "mailpit not ready: exited during startup; failed to start 6 times in a row; {BRAKED}"
        )
    );
    // Braked: no amount of waiting lets an automatic wake start it.
    let much_later = now.after(Duration::from_secs(3600));
    for cause in [Cause::Connection, Cause::Dependency("api".into())] {
        let why = refused(&m.wake_at("mail", cause, much_later).0).unwrap_or_default();
        assert!(
            why.starts_with("mail is not started again by itself"),
            "{why}"
        );
    }
}

/// The table: what each cause gets in each place of a streak.
#[test]
fn every_cause_in_every_place_of_a_streak() {
    #[derive(Clone, Copy, Debug)]
    enum Place {
        Fresh,
        Waiting,
        Braked,
    }
    let causes = || {
        vec![
            (Cause::Connection, false),
            (Cause::Dependency("api".into()), false),
            (Cause::Idle, false),
            (Cause::Command, true),
            (Cause::Watch("src".into()), true),
        ]
    };
    for place in [Place::Fresh, Place::Waiting, Place::Braked] {
        for (cause, deliberate) in causes() {
            let mut m = machine();
            let now = Now::current();
            let now = match place {
                Place::Fresh => now,
                // One failure, asked again at once: inside its 1 s backoff.
                Place::Waiting => {
                    let _ = fail_once(&mut m, Cause::Connection, now);
                    now
                }
                Place::Braked => streak(&mut m, 6, now),
            };
            let d = m.wake_at("mail", cause.clone(), now).0;
            let starts = matches!(d, Decision::Start(_));
            let expect = matches!(place, Place::Fresh) || deliberate;
            assert_eq!(starts, expect, "{place:?} × {cause:?}: {d:?}");
        }
    }
}

#[test]
fn a_person_lets_go_and_one_more_failure_brakes_again() {
    let mut m = machine();
    let now = streak(&mut m, 6, Now::current());
    assert!(m.table().braked("mail"));
    // `doze restart`'s wake (no stop before it, as `doze start` sends): one more try.
    let (d, _) = fail_once(&mut m, Cause::Command, now);
    assert!(matches!(d, Decision::Start(_)));
    assert!(
        m.table().braked("mail"),
        "the count stayed, so the seventh failure brakes at once"
    );
    // A stop starts the count over: a fresh streak, with its backoff from one second.
    let _ = m.stop("mail", Cause::Command);
    assert!(!m.table().braked("mail"));
    let v = m.table().get("mail", now).unwrap_or_default();
    assert_eq!(v.restart_count, 0);
    let (d, _) = fail_once(&mut m, Cause::Connection, now);
    assert!(matches!(d, Decision::Start(_)));
    assert_eq!(
        m.table().get("mail", now).unwrap_or_default().restart_count,
        1
    );
}

#[test]
fn failures_far_apart_are_no_streak() {
    let mut m = machine();
    let mut now = Now::current();
    for _ in 0..10 {
        let (d, _) = fail_once(&mut m, Cause::Connection, now);
        assert!(matches!(d, Decision::Start(_)), "{d:?}");
        now = now.after(STREAK_GAP);
    }
    let v = m.table().get("mail", now).unwrap_or_default();
    assert_eq!(v.restart_count, 1, "each failure began its own streak");
    assert!(!m.table().braked("mail"));
}

#[test]
fn asking_twice_changes_nothing_more() {
    let mut m = machine();
    let now = streak(&mut m, 6, Now::current());
    let version = m.table().version();
    let a = m.wake_at("mail", Cause::Connection, now).0;
    let b = m.wake_at("mail", Cause::Connection, now).0;
    assert_eq!(a, b);
    assert_eq!(m.table().version(), version, "a refused wake moves nothing");
    m.table_mut().let_go("mail");
    let once = m.table().get("mail", now);
    let v1 = m.table().version();
    m.table_mut().let_go("mail");
    assert_eq!(m.table().get("mail", now), once);
    assert_eq!(
        m.table().version(),
        v1,
        "letting go of nothing moves nothing"
    );
}

#[test]
fn a_crash_restart_is_never_held_back() {
    let mut m = machine();
    let now = Now::current();
    let _ = fail_once(&mut m, Cause::Connection, now);
    // A crash's restart timer is the restart policy's own backoff: the wake it sends is not held by a failed start's.
    let d = m.wake_at("mail", Cause::Restart, now).0;
    assert!(
        matches!(d, Decision::Refuse(Error::Failed(ref w)) if w.contains("cancelled")),
        "refused only as a restart nobody scheduled: {d:?}"
    );
}

#[test]
fn a_connection_waits_for_a_crash_s_restart() {
    use doze_engine::machine::Unit;
    use doze_engine::restart::Policy;
    let mut m = machine();
    let now = Now::current();
    let Decision::Start(boot) = m.wake_at("mail", Cause::Command, now).0 else {
        unreachable!()
    };
    let unit = Unit {
        pids: vec![1],
        backend: "127.0.0.1:1".into(),
        restart: Some(Restart {
            policy: Policy::OnFailure,
            backoff: Duration::from_secs(2),
            max_retries: 5,
        }),
        supervised: true,
        always_on: false,
        idle_after: None,
    };
    let (generation, ok, _) = m.register("mail", boot, unit, now);
    assert!(ok);
    let _ = m.boot_done("mail", boot, Duration::ZERO, now);
    let _ = m.exited("mail", generation, false, "exited with status 1", now);
    // Up for a moment, then dead: its restart is due in 2 s, and a connection meanwhile does not start it early.
    let early = m
        .wake_at("mail", Cause::Connection, now.after(Duration::from_secs(1)))
        .0;
    let why = refused(&early).unwrap_or_default();
    assert!(
        why.starts_with("mail failed; the next try is in 1s"),
        "{why}"
    );
    // A person does.
    assert!(matches!(
        m.wake_at("mail", Cause::Command, now.after(Duration::from_secs(1)))
            .0,
        Decision::Start(_)
    ));
}
