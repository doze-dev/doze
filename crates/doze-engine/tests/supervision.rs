//! Supervision with real processes: crash loops, steps, and the "nothing left behind" gate after a stop and after a
//! crash loop (the host killed outright is in `leftovers.rs`).

mod common;

use common::*;
use doze_engine::events::Kind;
use doze_engine::lifecycle::BRAKED;
use doze_engine::{Cause, Engine, ProcessSpec, State, Step};
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_takes_the_whole_tree() {
    let d = Dir::new("tree");
    let gc = d.file("gc.pid");
    let spec = ProcessSpec::new(run(&["grandchild", &gc.to_string_lossy()]), d.path()).port(1);
    let e = Engine::builder("t", d.path())
        .service(svc("web", spec))
        .build()
        .unwrap();
    e.wake("web", Cause::Command).await.unwrap();
    let (leader, grand) = (pid_of(&e, "web"), pid_in(&gc));
    assert!(leader > 0 && grand > 0 && doze_os::process::alive(grand));
    assert!(
        d.path().join("run/backend-web.pid").exists(),
        "the pid is recorded"
    );
    e.stop("web", Cause::Command).await.unwrap();
    assert!(
        all_gone(&[leader, grand]).await,
        "the grandchild went with its tree"
    );
    assert!(!d.path().join("run/backend-web.pid").exists());
}

/// How long one step of a real process may take before a test calls it stuck: a guard against a hang, not a budget. A
/// step is one start (the spawn and the 750 ms liveness check) or one exit heard. Green windows-11-arm runs take well
/// under a second for either; on a slow one the first tests in this file took 18 s where they take 1 (CI run
/// 48856539772).
const STEP: Duration = Duration::from_secs(60);

type Seen = Vec<(Kind, Cause, String)>;

/// Receives events into `seen` until `done` holds of them; whether it did before one event took longer than [`STEP`].
async fn until_seen(
    events: &mut tokio::sync::broadcast::Receiver<doze_engine::Event>,
    seen: &mut Seen,
    done: impl Fn(&Seen) -> bool,
) -> bool {
    while !done(seen) {
        match tokio::time::timeout(STEP, events.recv()).await {
            Ok(Ok(ev)) => seen.push((ev.kind, ev.cause, ev.detail)),
            _ => return false,
        }
    }
    true
}

/// How many of `kind` are in `seen`.
fn count(seen: &Seen, kind: Kind) -> usize {
    seen.iter().filter(|(k, ..)| *k == kind).count()
}

/// Run `n` of an `exitwhen` helper in `d` is ready: it exits now.
fn let_exit(d: &Dir, n: usize) {
    let go = d.file(&format!("exit-{n}"));
    assert!(std::fs::write(&go, "").is_ok(), "{go:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_crash_loop_restarts_then_gives_up_and_leaves_nothing() {
    let d = Dir::new("crash");
    // Each run exits 3 only once the engine has said it is ready (past its liveness check) and the test lets it, so
    // every exit is a crash, never a failed start, and each step waits on what the engine did. It used to live 1500 ms
    // by its own timer, three runs inside one 15 s deadline: a windows-11-arm runner whose process starts ran 7 times
    // slower than usual missed it (CI run 48856539772).
    let dir = d.path().to_string_lossy().into_owned();
    let spec = ProcessSpec::new(run(&["exitwhen", &dir, "3"]), d.path()).restart(quick_restart(2));
    let e = Engine::builder("t", d.path())
        .service(svc("worker", spec))
        .build()
        .unwrap();
    let mut events = e.events();
    e.wake("worker", Cause::Command).await.unwrap();
    let mut seen = Seen::new();
    for n in 1..=3 {
        let ready = until_seen(&mut events, &mut seen, |s| count(s, Kind::Ready) >= n).await;
        assert!(ready, "run {n} did not get ready: {seen:?}");
        let_exit(&d, n);
        let heard = until_seen(&mut events, &mut seen, |s| count(s, Kind::Crash) >= n).await;
        assert!(heard, "run {n}'s exit was not heard: {seen:?}");
    }
    let gave_up = until_seen(&mut events, &mut seen, |s| count(s, Kind::GiveUp) > 0).await;
    assert!(gave_up, "{seen:?}");
    let failed = eventually(STEP, || {
        e.get("worker").is_some_and(|i| i.state == State::Failed)
    })
    .await;
    assert!(failed, "{:?}", e.get("worker"));
    let w = e.get("worker").unwrap();
    assert_eq!(
        w.last_error,
        format!("exited with status 3; gave up after 2 restarts; {BRAKED}")
    );
    assert!(w.gave_up());
    assert_eq!(
        (count(&seen, Kind::Crash), count(&seen, Kind::Ready)),
        (3, 3)
    );
    assert!(
        seen.iter()
            .any(|(k, c, _)| *k == Kind::Wake && *c == Cause::Restart)
    );
    assert!(
        seen.iter()
            .any(|(k, _, d)| *k == Kind::GiveUp && d == "after 2 restarts")
    );
    assert!(
        seen.iter()
            .any(|(k, _, d)| *k == Kind::Crash && d == "exited with status 3")
    );
    assert!(!d.path().join("run/backend-worker.pid").exists());
    let pids: Vec<u32> = std::fs::read_to_string(d.file("runs"))
        .unwrap()
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .collect();
    assert_eq!(pids.len(), 3, "three runs, no fourth");
    assert!(all_gone(&pids).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_cancels_a_pending_restart() {
    let d = Dir::new("cancel");
    let mut r = quick_restart(5);
    r.backoff = Duration::from_millis(800);
    // It exits once ready and let go (as in the crash loop above): at 900 ms by its own timer, a liveness check 150 ms
    // late on a slow runner would have seen a failed start, not a crash.
    let dir = d.path().to_string_lossy().into_owned();
    let spec = ProcessSpec::new(run(&["exitwhen", &dir, "1"]), d.path()).restart(r);
    let e = Engine::builder("t", d.path())
        .service(svc("w", spec))
        .build()
        .unwrap();
    e.wake("w", Cause::Command).await.unwrap();
    let_exit(&d, 1);
    assert!(
        eventually(STEP, || e
            .get("w")
            .is_some_and(|i| i.state == State::Crashing))
        .await
    );
    e.stop("w", Cause::Command).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let w = e.get("w").unwrap();
    assert_eq!(
        (w.state, w.restart_count),
        (State::Reaped, 0),
        "nothing respawned behind the stop"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn setup_runs_once_per_data_folder_and_a_failed_on_ready_runs_again_alone() {
    let d = Dir::new("steps");
    let (setup_log, flag) = (d.file("setup.log"), d.file("ready.flag"));
    let mut spec = listener(&d, 0);
    spec.setup = vec![Step::argv(run(&["append", &setup_log.to_string_lossy()]))];
    spec.on_ready = vec![Step::argv(run(&["check", &flag.to_string_lossy()]))];
    let e = Engine::builder("t", d.path())
        .service(svc("api", spec))
        .build()
        .unwrap();
    let err = e.wake("api", Cause::Command).await.unwrap_err().to_string();
    assert!(
        err.starts_with("on_ready for \"api\": on_ready step"),
        "{err}"
    );
    // Go's words for a step that failed (its `exec.ExitError`).
    assert!(err.ends_with("failed: exit status 1"), "{err}");
    let api = e.get("api").unwrap();
    assert_eq!(api.state, State::Failed);
    std::fs::write(&flag, "").unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    assert!(e.get("api").unwrap().state.running());
    assert_eq!(
        lines(&d.file("starts")),
        1,
        "the command was not started again"
    );
    e.stop("api", Cause::Command).await.unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    assert_eq!(lines(&setup_log), 1, "setup ran once for this data folder");
    let marker = d.path().join("clusters/api/.doze-setup");
    assert!(std::fs::read_to_string(marker).is_ok_and(|s| s.len() == 65));
    let pid = pid_of(&e, "api");
    e.shutdown().await;
    assert!(all_gone(&[pid]).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_that_fails_releases_its_needs_and_says_why() {
    let d = Dir::new("failstart");
    let bad = ProcessSpec::new(run(&["exit", "7"]), d.path());
    let e = Engine::builder("t", d.path())
        .service(svc("api", bad).needs("db"))
        .service(svc("db", listener(&d, 0)))
        .build()
        .unwrap();
    let err = e.wake("api", Cause::Command).await.unwrap_err().to_string();
    assert!(
        err.starts_with("api not ready: exited immediately"),
        "{err}"
    );
    assert_eq!(e.get("api").unwrap().state, State::Failed);
    assert_eq!(e.get("db").unwrap().conns, 0, "the need was released");
    let pid = pid_of(&e, "db");
    e.shutdown().await;
    assert!(all_gone(&[pid]).await);
}

/// Audit B1: a `log` check reads this start's lines only, never an earlier run's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_log_check_waits_for_this_runs_line() {
    let d = Dir::new("logrun");
    let spec = listener(&d, 400).ready(doze_engine::Probe::Log("listening on".into()));
    let e = Engine::builder("t", d.path())
        .service(svc("api", spec))
        .build()
        .unwrap();
    e.wake("api", Cause::Command).await.unwrap();
    let first = pid_of(&e, "api");
    e.stop("api", Cause::Command).await.unwrap();
    let t = std::time::Instant::now();
    e.wake("api", Cause::Command).await.unwrap();
    assert!(
        t.elapsed() >= Duration::from_millis(400),
        "passed on the old run's line after {:?}",
        t.elapsed()
    );
    let second = pid_of(&e, "api");
    e.shutdown().await;
    assert!(all_gone(&[first, second]).await);
}

/// Audit 4, N1: the process crashes while the first start's `on_ready` runs. The waiter hears the crash, not a stop
/// nobody asked for, at once rather than when the step ends; with a policy the restart still comes.
///
/// Timed from the crash, not from the wake: how soon the process gets to its exit is the machine's speed (on a slow
/// windows-11-arm runner the wake took 7.6 s where green runs take under one, CI run 48076242426), while hearing the
/// crash at once is the engine's. The step outlasts any slow start, so a wake that waited for it cannot pass.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_crash_during_the_first_on_ready_is_reported_as_the_crash() {
    let d = Dir::new("firstready");
    // Alive past the 750 ms liveness check with room for a late timer (as in the crash loop above), then exits 3.
    let mut spec =
        ProcessSpec::new(run(&["exit", "3", "1500"]), d.path()).restart(quick_restart(1));
    spec.on_ready = vec![Step::argv(["sleep", "60"])];
    let e = Engine::builder("t", d.path())
        .service(svc("w", spec))
        .build()
        .unwrap();
    let mut events = e.events();
    let crashed = tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(ev) if ev.kind == Kind::Crash => return Some(std::time::Instant::now()),
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(_) => return None,
            }
        }
    });
    let t = std::time::Instant::now();
    let err = e.wake("w", Cause::Command).await.unwrap_err().to_string();
    let answered = std::time::Instant::now();
    assert_eq!(err, "w exited while it was getting ready");
    assert!(
        t.elapsed() < Duration::from_secs(40),
        "waited for the step: {:?}",
        t.elapsed()
    );
    let crashed = crashed.await.unwrap().expect("the crash was journalled");
    let after = answered.saturating_duration_since(crashed);
    assert!(after < Duration::from_secs(2), "{after:?} after the crash");
    let restarted = eventually(Duration::from_secs(20), || {
        e.get("w").is_some_and(|i| i.restart_count >= 1)
    })
    .await;
    assert!(restarted, "{:?}", e.get("w"));
    e.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_that_keeps_failing_backs_off_is_braked_and_says_the_cause() {
    let d = Dir::new("brake");
    let bind = "listen tcp 127.0.0.1:8025: bind: address already in use";
    let spec = ProcessSpec::new(run(&["partial", bind, "1"]), d.path()).restart(quick_restart(2));
    let e = Engine::builder("t", d.path())
        .service(svc("mail", spec))
        .build()
        .unwrap();
    e.explain_failures_with(std::sync::Arc::new(|t: &str| {
        t.contains("address already in use")
            .then(|| "127.0.0.1:8025 is held by post's mail".to_owned())
    }));
    let (mut tries, mut refused) = (0, 0);
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !e.get("mail").unwrap().gave_up() && std::time::Instant::now() < deadline {
        // What a client retrying every 20 ms does to it: most of its wakes are refused while the backoff runs.
        match e.wake("mail", Cause::Connection).await {
            Err(err) if err.to_string().contains("the next try is in") => refused += 1,
            Err(_) => tries += 1,
            Ok(_) => unreachable!("it never starts"),
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let w = e.get("mail").unwrap();
    assert!(w.gave_up(), "{w:?}");
    assert_eq!(tries, 3, "a budget of 2 brakes the third failure in a row");
    assert!(refused > 0, "the backoff refused the wakes in between");
    assert_eq!(
        w.last_error.lines().next().unwrap_or_default(),
        format!(
            "127.0.0.1:8025 is held by post's mail; failed to start 3 times in a row; {BRAKED}"
        )
    );
    assert!(w.last_error.contains(bind), "the log line stays below");
    let err = e
        .wake("mail", Cause::Connection)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.starts_with(
            "mail is not started again by itself: 127.0.0.1:8025 is held by post's mail"
        ),
        "{err}"
    );
    // A person's wake tries once more; it fails again, and is braked again at once.
    assert!(e.wake("mail", Cause::Command).await.is_err());
    assert!(e.get("mail").unwrap().gave_up());
}
