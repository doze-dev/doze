//! Go's `registry_test.go` and `subscribe_test.go`, and the exit decisions of `runtime.watch`, as table tests.

use super::*;
use crate::restart::{Policy, STABILITY_WINDOW, backoff_for};
use crate::spoken;

fn t0() -> Now {
    Now::current()
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

#[test]
fn connections_move_between_active_and_idle() {
    let (mut t, now) = (Table::new(), t0());
    t.mark_booting("db");
    t.mark_running("db", "127.0.0.1:1", 42, now);
    assert_eq!(t.state("db"), Some(State::Idle));
    assert_eq!(t.acquire("db"), 1);
    assert_eq!(t.state("db"), Some(State::Active));
    assert_eq!(t.acquire("db"), 2);
    assert_eq!(t.release("db", now), 1);
    assert_eq!(t.state("db"), Some(State::Active));
    assert_eq!(t.release("db", now), 0);
    assert_eq!(t.state("db"), Some(State::Idle));
    // Never below zero.
    assert_eq!(t.release("db", now), 0);
}

#[test]
fn reapable_only_after_the_idle_time_and_never_when_held_or_pinned() {
    let (mut t, now) = (Table::new(), t0());
    t.mark_running("a", "", 1, now);
    t.mark_running("b", "", 2, now);
    t.mark_running("c", "", 3, now);
    t.acquire("b");
    assert!(t.toggle_pin("c"));
    assert!(t.reapable(Some(secs(10)), now.after(secs(9))).is_empty());
    assert_eq!(t.reapable(Some(secs(10)), now.after(secs(10))), vec!["a"]);
    // No default and no time of its own: never.
    assert!(t.reapable(None, now.after(secs(1000))).is_empty());
}

/// A page polled through the front door is held for each request and let go between two: it reads idle there, and as long
/// as the next one comes within the idle time it is never put to sleep, however long that goes on. The process stays, so
/// the next request finds it as it was.
#[test]
fn requests_closer_than_the_idle_time_keep_it_from_sleeping() {
    let (mut t, now) = (Table::new(), t0());
    t.mark_running("queue", "127.0.0.1:9", 7, now);
    let limit = Some(secs(20));
    for poll in 1..=50 {
        let at = now.after(secs(poll * 19));
        assert!(t.reapable(limit, at).is_empty(), "before poll {poll}");
        t.acquire("queue");
        t.release("queue", at);
        let v = t.get("queue", at).unwrap();
        assert_eq!((v.state, v.pid), (State::Idle, 7));
    }
    let last = now.after(secs(50 * 19));
    assert!(t.reapable(limit, last.after(secs(19))).is_empty());
    assert_eq!(t.reapable(limit, last.after(secs(20))), vec!["queue"]);
}

#[test]
fn the_next_reap_is_the_first_idle_deadline_and_none_when_nothing_can_sleep() {
    let (mut t, now) = (Table::new(), t0());
    // Nothing running: no deadline, so the reaper sets no timer.
    assert_eq!(t.next_reap(Some(secs(10))), None);
    t.set_idle_policy("quick", false, Some(secs(5)));
    t.mark_running("quick", "", 1, now);
    t.mark_running("dflt", "", 2, now);
    t.mark_running("held", "", 3, now);
    t.acquire("held");
    t.mark_running("pinned", "", 4, now);
    assert!(t.toggle_pin("pinned"));
    assert_eq!(t.next_reap(Some(secs(10))), Some(now.mono + secs(5)));
    // The deadline is exactly where `reapable` starts naming it.
    assert!(t.reapable(Some(secs(10)), now.after(secs(4))).is_empty());
    assert_eq!(
        t.reapable(Some(secs(10)), now.after(secs(5))),
        vec!["quick"]
    );
    // Without a default, only an instance with its own time has a deadline.
    t.acquire("quick");
    assert_eq!(t.next_reap(None), None);
    assert_eq!(t.next_reap(Some(secs(10))), Some(now.mono + secs(10)));
}

#[test]
fn the_same_health_answer_again_moves_nothing() {
    let (mut t, now) = (Table::new(), t0());
    t.mark_running("api", "", 1, now);
    t.set_healthy("api", true);
    let v = t.version();
    t.set_healthy("api", true);
    assert_eq!(
        t.version(),
        v,
        "a repeat would wake every watcher of the version"
    );
    t.set_healthy("api", false);
    assert_ne!(t.version(), v);
}

#[test]
fn idle_time_is_per_instance() {
    let (mut t, now) = (Table::new(), t0());
    t.set_idle_policy("quick", false, Some(secs(1)));
    t.set_idle_policy("slow", false, Some(secs(100)));
    t.mark_running("quick", "", 1, now);
    t.mark_running("slow", "", 2, now);
    t.mark_running("dflt", "", 3, now);
    assert_eq!(t.reapable(None, now.after(secs(2))), vec!["quick"]);
    assert_eq!(
        t.reapable(Some(secs(50)), now.after(secs(60))),
        vec!["dflt", "quick"]
    );
}

#[test]
fn always_on_is_active_with_nothing_holding_it() {
    let (mut t, now) = (Table::new(), t0());
    t.set_idle_policy("worker", true, None);
    t.mark_running("worker", "", 7, now);
    assert_eq!(t.state("worker"), Some(State::Active));
    t.acquire("worker");
    t.release("worker", now);
    assert_eq!(t.state("worker"), Some(State::Active));
    assert!(t.reapable(Some(secs(1)), now.after(secs(100))).is_empty());
}

#[test]
fn reaped_clears_what_describes_a_process_and_keeps_the_rest() {
    let (mut t, now) = (Table::new(), t0());
    t.set_tainted("db", true);
    t.toggle_pin("db");
    t.mark_running("db", "sock", 9, now);
    t.acquire("db");
    t.set_healthy("db", true);
    t.mark_reaped("db");
    let v = t.get("db", now).unwrap_or_default();
    assert_eq!(
        (v.state, v.pid, v.conns, v.backend.as_str()),
        (State::Reaped, 0, 1, ""),
        "holds survive: whoever holds it releases it later"
    );
    assert_eq!((v.started_at, v.idle_since, v.healthy), (None, None, None));
    assert!(v.tainted && v.keep_awake, "taint and pin survive a stop");
    // A fresh start clears the error but not the taint.
    t.set_error("db", "boom");
    t.mark_booting("db");
    let v = t.get("db", now).unwrap_or_default();
    assert!(v.last_error.is_empty() && v.tainted);
}

#[test]
fn snapshot_is_sorted() {
    let (mut t, now) = (Table::new(), t0());
    for n in ["c", "a", "b"] {
        t.declare(n);
    }
    let names: Vec<_> = t.snapshot(now).into_iter().map(|i| i.name).collect();
    assert_eq!(names, ["a", "b", "c"]);
}

#[test]
fn transitions_ignore_connection_churn() {
    let (mut t, now) = (Table::new(), t0());
    t.mark_running("db", "", 1, now);
    assert_eq!(t.take_transitions(now).len(), 1);
    t.acquire("db");
    let moved = t.take_transitions(now);
    assert_eq!(moved.len(), 1, "idle to active is a transition");
    let v0 = t.version();
    t.acquire("db");
    t.release("db", now);
    assert!(
        t.take_transitions(now).is_empty(),
        "churn while active is not"
    );
    assert!(t.version() > v0, "but the version moves");
    t.toggle_pin("db");
    assert_eq!(t.take_transitions(now).len(), 1, "a pin is");
}

fn on_failure(max: u32) -> Restart {
    Restart {
        policy: Policy::OnFailure,
        backoff: secs(1),
        max_retries: max,
    }
}

fn crash(t: &mut Table, restart: Option<Restart>, now: Now) -> AfterExit {
    let exit = Exit {
        success: false,
        text: "exited with status 1",
        restart,
        supervised: true,
        shutting_down: false,
    };
    t.exited("api", exit, now)
}

#[test]
fn a_crash_loop_is_crashing_then_failed() {
    let (mut t, now) = (Table::new(), t0());
    for attempt in 1..=2 {
        t.mark_running("api", "", 5, now);
        let got = crash(&mut t, Some(on_failure(2)), now);
        let delay = backoff_for(secs(1), attempt);
        assert_eq!(
            got,
            AfterExit::Restart {
                delay,
                attempt,
                max: 2
            }
        );
        let v = t.get("api", now).unwrap_or_default();
        assert_eq!(v.state, State::Crashing);
        assert_eq!(v.restart_max, 2);
        assert_eq!(
            v.last_error,
            format!(
                "exited with status 1; restarting ({attempt}/2) in {}",
                spoken::duration(delay)
            )
        );
    }
    t.mark_running("api", "", 5, now);
    assert_eq!(
        crash(&mut t, Some(on_failure(2)), now),
        AfterExit::GaveUp { max: 2 }
    );
    let v = t.get("api", now).unwrap_or_default();
    assert_eq!(v.state, State::Failed);
    assert_eq!(
        v.last_error,
        format!("exited with status 1; gave up after 2 restarts; {BRAKED}")
    );
    assert!(t.braked("api"), "nothing automatic starts it again");
}

/// While its own restart is on its way it says why the run before ended; a start that somebody asked for begins afresh.
#[test]
fn the_reason_of_a_crash_stays_until_the_restart_runs() {
    let (mut t, now) = (Table::new(), t0());
    let said = |t: &Table| t.get("api", now).unwrap_or_default().last_error;
    t.mark_running("api", "", 5, now);
    let _ = crash(&mut t, Some(on_failure(2)), now);
    let why = said(&t);
    assert!(why.starts_with("exited with status 1"), "{why}");
    t.mark_booting("api");
    assert_eq!(said(&t), why);
    t.mark_running("api", "", 6, now);
    assert_eq!(said(&t), "");
    t.set_error("api", "of before");
    t.mark_booting("api");
    assert_eq!(said(&t), "");
}

#[test]
fn a_long_life_resets_the_budget() {
    let (mut t, now) = (Table::new(), t0());
    t.mark_running("api", "", 5, now);
    let _ = crash(&mut t, Some(on_failure(1)), now);
    t.mark_running("api", "", 5, now);
    let later = now.after(STABILITY_WINDOW);
    assert!(matches!(
        crash(&mut t, Some(on_failure(1)), later),
        AfterExit::Restart { attempt: 1, .. }
    ));
}

#[test]
fn exits_without_a_restart_say_why() {
    let (mut t, now) = (Table::new(), t0());
    t.mark_running("api", "", 5, now);
    assert_eq!(crash(&mut t, None, now), AfterExit::Stays);
    assert_eq!(
        t.get("api", now).unwrap_or_default().last_error,
        "exited with status 1; not restarted"
    );
    let ok = Exit {
        success: true,
        text: "exited with status 0",
        restart: Some(on_failure(3)),
        supervised: true,
        shutting_down: false,
    };
    t.mark_running("api", "", 5, now);
    assert_eq!(t.exited("api", ok, now), AfterExit::Stays);
    let v = t.get("api", now).unwrap_or_default();
    assert_eq!(
        (v.state, v.last_error.as_str()),
        (State::Reaped, "exited with status 0 and was not restarted")
    );
    let backend = Exit {
        supervised: false,
        restart: None,
        ..ok
    };
    t.mark_running("db", "", 6, now);
    t.exited("db", backend, now);
    let v = t.get("db", now).unwrap_or_default();
    assert_eq!(v.state, State::Failed);
    assert_eq!(
        v.last_error,
        "exited unexpectedly; it wakes again on the next connection"
    );
}

#[test]
fn nothing_restarts_while_shutting_down() {
    let (mut t, now) = (Table::new(), t0());
    t.mark_running("api", "", 5, now);
    let exit = Exit {
        success: false,
        text: "exited with status 1",
        restart: Some(on_failure(5)),
        supervised: true,
        shutting_down: true,
    };
    assert_eq!(t.exited("api", exit, now), AfterExit::Stays);
    assert_eq!(t.state("api"), Some(State::Reaped));
}

#[test]
fn done_clears_the_error() {
    let (mut t, now) = (Table::new(), t0());
    t.set_error("migrate", "x");
    t.mark_done("migrate");
    let v = t.get("migrate", now).unwrap_or_default();
    assert_eq!((v.state, v.last_error.as_str()), (State::Done, ""));
}

#[test]
fn a_restart_that_is_booting_still_shows_its_try() {
    let (mut t, now) = (Table::new(), t0());
    t.mark_running("api", "x", 5, now);
    let _ = crash(&mut t, Some(on_failure(5)), now);
    t.mark_booting("api");
    let v = t.get("api", now).unwrap_or_default();
    assert_eq!(
        (v.state, v.restart_count, v.restart_max),
        (State::Booting, 1, 5)
    );
    assert_eq!((v.pid, v.backend.as_str()), (0, ""));
}
