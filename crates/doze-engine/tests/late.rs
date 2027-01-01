//! A start whose readiness something else owns (a container's, in the containers engine) and that is late: as a state
//! table, and with a real process. Being late stops nothing, whoever waits hears why, and the instance is ready once its
//! owner says so.

mod common;

use common::*;
use doze_engine::lifecycle::Now;
use doze_engine::machine::{Decision, Effect, Machine, Unit};
use doze_engine::ready::{Late, NotReady, Readied, Readiness};
use doze_engine::stack::{BoxFuture, Endpoint};
use doze_engine::{Cause, Engine, Error, PlanCtx, Planned, Planner, Service, State};
use doze_module_proto::msg::run::{Plan, Process};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tokio::sync::watch;

const WHY: &str = "not ready within 60 s: port 5432 does not listen";
const IDLE: Duration = Duration::from_secs(120);
const NONE: Duration = Duration::ZERO;

/// Where a machine is when it is fed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum In {
    /// Its start is under way, its processes not registered.
    Booting,
    /// Registered, its start not over.
    Registered,
    Ready,
    Late,
    /// Registered, and stopped by someone before its start was over.
    Cancelled,
    /// Late, and being stopped.
    Stopping,
}
const IN: [In; 6] = [
    In::Booting,
    In::Registered,
    In::Ready,
    In::Late,
    In::Cancelled,
    In::Stopping,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fed {
    Late,
    ReadyAfterAll,
    /// The same said of another unit.
    AnotherReady,
    Ended,
    Stopped,
}
const FED: [Fed; 5] = [
    Fed::Late,
    Fed::ReadyAfterAll,
    Fed::AnotherReady,
    Fed::Ended,
    Fed::Stopped,
];

struct Fixture {
    m: Machine,
    boot: u64,
    generation: u64,
    now: Now,
}

#[allow(clippy::panic, clippy::unwrap_used)] // WHY: test code
fn at(phase: In) -> Fixture {
    let mut m = Machine::new(["pg".to_string()], "doze.hcl", Some(IDLE));
    let now = Now::current();
    let Decision::Start(boot) = m.wake_at("pg", Cause::Connection, now).0 else {
        panic!("not a start");
    };
    let mut f = Fixture {
        m,
        boot,
        generation: 0,
        now,
    };
    if phase == In::Booting {
        return f;
    }
    let unit = Unit {
        pids: vec![7],
        backend: "127.0.0.1:1".into(),
        restart: None,
        supervised: false,
        always_on: false,
        idle_after: None,
    };
    f.generation = f.m.register("pg", boot, unit, now).0;
    match phase {
        In::Ready => {
            assert!(f.m.boot_done("pg", boot, NONE, now).0);
        }
        In::Late | In::Stopping => drop(f.m.boot_late("pg", boot, WHY, NONE, now)),
        _ => {}
    }
    if matches!(phase, In::Cancelled | In::Stopping) {
        let _ = f.m.stop("pg", Cause::Command).unwrap();
    }
    f
}

#[allow(clippy::unwrap_used)] // WHY: test code
fn feed(f: &mut Fixture, fed: Fed) -> Vec<Effect> {
    let (g, now) = (f.generation, f.now);
    match fed {
        Fed::Late => f.m.boot_late("pg", f.boot, WHY, NONE, now),
        Fed::ReadyAfterAll => f.m.late_ready("pg", g, NONE, now),
        Fed::AnotherReady => f.m.late_ready("pg", g + 100, NONE, now),
        Fed::Ended => f.m.exited("pg", g, true, "exited", now),
        Fed::Stopped => f.m.stop("pg", Cause::Command).unwrap(),
    }
}

/// Whether it runs, whether it is late, whether a start is under way.
type Is = (bool, bool, bool);

fn is(f: &Fixture) -> Is {
    let running = f.m.table().state("pg").is_some_and(|s| s.running());
    (running, f.m.table().late("pg").is_some(), f.m.pending("pg"))
}

#[test]
fn every_state_fed_everything_goes_where_the_table_says() {
    const BOOTING: Is = (false, false, true);
    const STARTING: Is = (true, false, true);
    const READY: Is = (true, false, false);
    const LATE: Is = (true, true, false);
    const ENDED: Is = (false, false, false);
    // Registered and cancelled: its start still to say so.
    const LEAVING: Is = (false, false, true);
    // From, fed, to, whether its unit is stopped.
    let table: [(In, Fed, Is, bool); 30] = [
        // Nothing runs: a start is late only of processes that do.
        (In::Booting, Fed::Late, (false, false, false), false),
        (In::Booting, Fed::ReadyAfterAll, BOOTING, false),
        (In::Booting, Fed::AnotherReady, BOOTING, false),
        (In::Booting, Fed::Ended, BOOTING, false),
        (In::Booting, Fed::Stopped, BOOTING, false),
        (In::Registered, Fed::Late, LATE, false),
        (In::Registered, Fed::ReadyAfterAll, STARTING, false),
        (In::Registered, Fed::AnotherReady, STARTING, false),
        (In::Registered, Fed::Ended, LEAVING, false),
        (In::Registered, Fed::Stopped, STARTING, true),
        (In::Ready, Fed::Late, READY, false),
        (In::Ready, Fed::ReadyAfterAll, READY, false),
        (In::Ready, Fed::AnotherReady, READY, false),
        (In::Ready, Fed::Ended, ENDED, false),
        (In::Ready, Fed::Stopped, READY, true),
        (In::Late, Fed::Late, LATE, false),
        (In::Late, Fed::ReadyAfterAll, READY, false),
        (In::Late, Fed::AnotherReady, LATE, false),
        (In::Late, Fed::Ended, ENDED, false),
        (In::Late, Fed::Stopped, LATE, true),
        (In::Cancelled, Fed::Late, READY, false),
        (In::Cancelled, Fed::ReadyAfterAll, STARTING, false),
        (In::Cancelled, Fed::AnotherReady, STARTING, false),
        (In::Cancelled, Fed::Ended, STARTING, false),
        (In::Cancelled, Fed::Stopped, STARTING, false),
        (In::Stopping, Fed::Late, LATE, false),
        (In::Stopping, Fed::ReadyAfterAll, LATE, false),
        (In::Stopping, Fed::AnotherReady, LATE, false),
        (In::Stopping, Fed::Ended, LATE, false),
        (In::Stopping, Fed::Stopped, LATE, false),
    ];
    for from in IN {
        for fed in FED {
            let rows = table.iter().filter(|r| (r.0, r.1) == (from, fed)).count();
            assert_eq!(rows, 1, "{from:?} fed {fed:?}");
        }
    }
    for (from, fed, to, stops) in table {
        let mut f = at(from);
        let fx = feed(&mut f, fed);
        assert_eq!(is(&f), to, "{from:?} fed {fed:?}");
        let stopped = fx.iter().any(|e| matches!(e, Effect::StopUnit { .. }));
        assert_eq!(stopped, stops, "{from:?} fed {fed:?}: {fx:?}");
        // Fed the same again, it stays where it is and asks for nothing.
        let again = feed(&mut f, fed);
        assert_eq!(is(&f), to, "{from:?} fed {fed:?} twice");
        assert!(
            !again
                .iter()
                .any(|e| matches!(e, Effect::StopUnit { .. } | Effect::Journal(_))),
            "{from:?} fed {fed:?} twice: {again:?}"
        );
    }
}

#[test]
fn a_late_one_says_why_and_a_connection_is_let_through() {
    let mut f = at(In::Late);
    let v = f.m.table().get("pg", f.now).unwrap();
    assert_eq!((v.state, v.last_error.as_str()), (State::Idle, WHY));
    assert_eq!(v.restart_count, 0, "no failure in a row");
    let mut wake = |cause: Cause| f.m.wake_at("pg", cause, f.now).0;
    assert_eq!(wake(Cause::Connection), Decision::Running);
    for cause in [Cause::Command, Cause::Dependency("api".into())] {
        assert_eq!(wake(cause), Decision::Refuse(Error::Timeout(WHY.into())));
    }
    let _ = feed(&mut f, Fed::ReadyAfterAll);
    let v = f.m.table().get("pg", f.now).unwrap();
    assert_eq!((v.state, v.last_error.as_str()), (State::Idle, ""));
    assert_eq!(
        f.m.wake_at("pg", Cause::Command, f.now).0,
        Decision::Running
    );
}

/// What a late one's owner says of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    /// It may be setting itself up: not long up, or past its first hour and at work.
    SettingUp,
    /// It has had its time and does nothing.
    DoingNothing,
    Ready,
}

const SAID: [Said; 3] = [Said::SettingUp, Said::DoingNothing, Said::Ready];

fn say(f: &mut Fixture, said: Said, generation: u64, now: Now) {
    let setting_up = match said {
        Said::Ready => return drop(f.m.late_ready("pg", generation, NONE, now)),
        Said::SettingUp => true,
        Said::DoingNothing => false,
    };
    let why = WHY.into();
    f.m.late_said("pg", generation, &Late { why, setting_up }, now);
}

/// When the idle rule puts it to sleep, from what its owner said last and before that: never while it may be setting
/// itself up, else its idle time after its owner first said otherwise. No length of time decides it here.
#[test]
fn a_late_one_sleeps_when_its_owner_has_said_that_it_does_nothing() {
    use Said::{DoingNothing, Ready, SettingUp};
    let hour = Duration::from_secs(3600);
    // Said after two hours, then an hour later: what the idle time counts from.
    let table: [(Said, Said, Option<Duration>); 9] = [
        (SettingUp, SettingUp, None),
        (SettingUp, DoingNothing, Some(hour * 3)),
        (SettingUp, Ready, Some(hour * 3)),
        (DoingNothing, SettingUp, None),
        (DoingNothing, DoingNothing, Some(hour * 2)),
        (DoingNothing, Ready, Some(hour * 3)),
        // Ready is ready: nothing said of its lateness later counts.
        (Ready, SettingUp, Some(hour * 2)),
        (Ready, DoingNothing, Some(hour * 2)),
        (Ready, Ready, Some(hour * 2)),
    ];
    for first in SAID {
        for then in SAID {
            let rows = table.iter().filter(|r| (r.0, r.1) == (first, then));
            assert_eq!(rows.count(), 1, "{first:?} then {then:?}");
        }
    }
    for (first, then, from) in table {
        let mut f = at(In::Late);
        let (t0, g) = (f.now, f.generation);
        assert_eq!(f.m.table().next_reap(Some(IDLE)), None, "said by nobody");
        say(&mut f, first, g, t0.after(hour * 2));
        for now in [hour * 3, hour * 3 + IDLE / 2] {
            say(&mut f, then, g, t0.after(now));
            // Of another unit: nothing.
            say(&mut f, SettingUp, g + 1, t0.after(now));
            let case = format!("{first:?} then {then:?}, said at {now:?}");
            let due = from.map(|from| t0.after(from + IDLE).mono);
            assert_eq!(f.m.table().next_reap(Some(IDLE)), due, "{case}");
            let idle = f.m.table().get("pg", t0).unwrap().idle_since;
            assert_eq!(idle.is_some(), from.is_some(), "{case}: counted down");
        }
        let slept = |f: &mut Fixture, after: Duration| f.m.reap(t0.after(after)).len();
        let ms = Duration::from_millis(1);
        match from {
            None => assert_eq!(slept(&mut f, hour * 100), 0, "{first:?} then {then:?}"),
            Some(from) => {
                assert_eq!(
                    slept(&mut f, from + IDLE - ms),
                    0,
                    "{first:?} then {then:?}"
                );
                assert_eq!(slept(&mut f, from + IDLE), 1, "{first:?} then {then:?}");
            }
        }
    }
}

/// The reason is its owner's, as it stands now; the lines of its log under it stay.
#[test]
fn what_is_said_of_a_late_one_replaces_the_reason_and_not_the_log_under_it() {
    let mut f = at(In::Registered);
    let quoted = format!("pg {WHY}\nloading 40%");
    let _ = f.m.boot_late("pg", f.boot, &quoted, NONE, f.now);
    let (g, now) = (f.generation, f.now);
    let error = |f: &Fixture| f.m.table().get("pg", f.now).unwrap().last_error;
    say(&mut f, Said::SettingUp, g, now);
    let before = f.m.table().version();
    assert_eq!(error(&f), quoted);
    say(&mut f, Said::SettingUp, g, now);
    assert_eq!(f.m.table().version(), before, "no news");
    let why = format!("{WHY}; it is at work");
    let at_work = Late {
        why: why.clone(),
        setting_up: true,
    };
    f.m.late_said("pg", g, &at_work, now);
    assert_eq!(error(&f), format!("pg {why}\nloading 40%"));
}

/// A process whose owner says it is late, then what it is at, and later that it is ready.
#[derive(Debug)]
struct Owned {
    /// `None`: ready.
    said: watch::Sender<Option<Late>>,
    /// What is done in it before it serves waits for this.
    gate: watch::Sender<bool>,
    /// How often that was begun.
    begun: AtomicU32,
    /// What it is at once it is ready.
    at_work: watch::Sender<Option<String>>,
}

impl Owned {
    fn new(said: Option<Late>) -> Arc<Owned> {
        Arc::new(Owned {
            said: watch::Sender::new(said),
            gate: watch::Sender::new(true),
            begun: AtomicU32::new(0),
            at_work: watch::Sender::new(None),
        })
    }

    fn begun(&self) -> u32 {
        self.begun.load(Ordering::SeqCst)
    }
}

impl Planner for Owned {
    fn plan<'a>(&'a self, _ctx: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        let process = Process {
            name: "pg".into(),
            program: HELPER.into(),
            args: vec!["listen".into(), "0".into()],
            env: [("PORT".to_owned(), "0".to_owned())].into(),
            dir: None,
            after: Vec::new(),
            ready: None,
            hooks: Vec::new(),
            stop: None,
            stop_grace_ms: Some(1000),
            notify: false,
        };
        let planned = Planned {
            plan: Plan {
                processes: vec![process],
            },
            endpoint: Endpoint {
                backend: "127.0.0.1:1".into(),
            },
            restart: None,
            supervised: false,
            ready_within: Duration::from_secs(5),
        };
        Box::pin(async { Ok(planned) })
    }

    fn before_serving(&self) -> BoxFuture<'_, ()> {
        let mut gate = self.gate.subscribe();
        self.begun.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            let _ = gate.wait_for(|open| *open).await;
        })
    }

    fn readiness(&self) -> Option<&dyn Readiness> {
        Some(self)
    }
}

impl Readiness for Owned {
    fn wait(&self) -> BoxFuture<'_, Result<Readied, NotReady>> {
        let ready = self.said.borrow().is_none();
        Box::pin(async move {
            if ready {
                Ok(Readied::Checked)
            } else {
                Err(NotReady::Late(WHY.into()))
            }
        })
    }

    fn late_now(&self, known: Option<Late>) -> BoxFuture<'_, Option<Late>> {
        let mut said = self.said.subscribe();
        Box::pin(async move {
            let now = said.wait_for(|s| s.is_none() || *s != known).await;
            now.ok().and_then(|s| s.clone())
        })
    }

    fn at_work(&self) -> Option<String> {
        self.at_work.borrow().clone()
    }

    fn no_more_at_work(&self) -> BoxFuture<'_, ()> {
        let mut at = self.at_work.subscribe();
        Box::pin(async move {
            let _ = at.wait_for(Option::is_none).await;
        })
    }
}

/// A database that is awake in the middle of its first start: what needs it is started after that, and says meanwhile what it
/// waits for. A connection to it goes through, and what needs it only to have started does not wait.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_needs_one_at_work_on_its_first_start_waits_for_that() {
    use doze_engine::stack::{Need, When};
    let d = Dir::new("at-work");
    let pg = Owned::new(None);
    pg.at_work.send_replace(Some("pg may be at work".into()));
    let need = |when| Need {
        name: "pg".into(),
        when,
    };
    let of = |name: &str, when| Service {
        needs: vec![need(when)],
        ..Service::planned(name, Owned::new(None))
    };
    let e = Engine::builder("t", d.path())
        .service(Service::planned("pg", pg.clone()))
        .service(of("web", When::Healthy))
        .service(of("early", When::Started))
        .build()
        .unwrap();
    let web = {
        let e = e.clone();
        tokio::spawn(async move { e.wake("web", Cause::Command).await })
    };
    let said = || e.doing("web").map(|d| d.said) == Some("pg may be at work".into());
    assert!(eventually(Duration::from_secs(5), said).await);
    assert!(e.wake("pg", Cause::Connection).await.is_ok());
    assert!(e.wake("early", Cause::Command).await.is_ok());
    assert!(!web.is_finished());
    assert_eq!(e.get("web").unwrap().state, State::Booting);
    // It ended meanwhile: it is up again before what needs it is.
    // Windows has no word that ends it from outside.
    if cfg!(unix) {
        let first = pid_of(&e, "pg");
        doze_os::process::terminate(first).unwrap();
        assert!(all_gone(&[first]).await);
    }
    pg.at_work.send_replace(None);
    assert!(web.await.unwrap().is_ok());
    assert!(e.doing("web").is_none());
    assert!(e.get("pg").unwrap().state.running());
    e.shutdown().await;
}

/// A save of what waits for a first start: the first start is not cut and not begun again, and what is started after it runs
/// the code last saved.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_while_a_first_start_is_waited_for_cuts_nothing() {
    use doze_engine::stack::{Need, When};
    let d = Dir::new("save-at-work");
    let src = d.file("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.ts"), "0").unwrap();
    let pg = Owned::new(None);
    pg.at_work.send_replace(Some("pg may be at work".into()));
    let spec = listener(&d, 0)
        .env("LOADS", &src.join("a.ts").to_string_lossy())
        .env("LOADED", &d.file("loaded").to_string_lossy());
    let need = Need {
        name: "pg".into(),
        when: When::Healthy,
    };
    let web = Service {
        needs: vec![need],
        ..svc("web", spec).watch(&src, &["*.ts"])
    };
    let e = Engine::builder("t", d.path())
        .service(Service::planned("pg", pg.clone()))
        .service(web)
        .build()
        .unwrap();
    let up = {
        let e = e.clone();
        tokio::spawn(async move { e.wake("web", Cause::Command).await })
    };
    let waits = || e.doing("web").is_some();
    assert!(eventually(Duration::from_secs(5), waits).await);
    let first = pid_of(&e, "pg");
    for text in ["1", "2"] {
        std::fs::write(src.join("a.ts"), text).unwrap();
        // Long enough to be noticed, and for a restart to do its harm.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(pid_of(&e, "pg"), first, "the first start was cut");
        assert!(waits() && !up.is_finished(), "{:?}", e.get("web"));
        assert_eq!(lines(&d.file("starts")), 0, "started before it was over");
    }
    pg.at_work.send_replace(None);
    assert!(up.await.unwrap().is_ok());
    let runs = || std::fs::read_to_string(d.file("loaded")).is_ok_and(|s| s == "2");
    assert!(eventually(Duration::from_secs(10), runs).await);
    assert_eq!(pid_of(&e, "pg"), first);
    assert_eq!(pg.begun(), 1);
    e.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_process_runs_on_and_is_ready_when_its_owner_says_so() {
    let d = Dir::new("late");
    let late = |why: &str, setting_up| {
        let why = why.into();
        Some(Late { why, setting_up })
    };
    let pg = Owned::new(late(WHY, true));
    let e = Engine::builder("t", d.path())
        .service(Service::planned("pg", pg.clone()))
        .build()
        .unwrap();
    let why = e.wake("pg", Cause::Connection).await.unwrap_err();
    assert!(matches!(why, Error::Timeout(_)), "{why:?}");
    assert!(why.to_string().starts_with(&format!("pg {WHY}")), "{why}");
    let v = e.get("pg").unwrap();
    assert!(v.state.running(), "{:?}", v.state);
    assert!(v.last_error.contains(WHY));
    let pid = pid_of(&e, "pg");
    assert!(doze_os::process::tree_alive(pid), "it was not stopped");
    // The next connection is tried, on the same process.
    assert!(e.wake("pg", Cause::Connection).await.is_ok());
    assert!(e.wake("pg", Cause::Command).await.is_err());
    let busy = "not ready within 60 s, and busy";
    for (why, setting_up) in [(busy, true), (WHY, false)] {
        pg.said.send_replace(late(why, setting_up));
        let heard = eventually(Duration::from_secs(5), || {
            let v = e.get("pg").unwrap();
            v.last_error.contains(why) && v.idle_since.is_none() == setting_up
        });
        assert!(heard.await, "{why}");
    }
    assert_eq!(pg.begun(), 1, "before the first connection is let through");
    pg.gate.send_replace(false);
    pg.said.send_replace(None);
    assert!(eventually(Duration::from_secs(5), || pg.begun() == 2).await);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let v = e.get("pg").unwrap();
    assert!(!v.last_error.is_empty(), "ready before that was done");
    pg.gate.send_replace(true);
    let settled = eventually(Duration::from_secs(5), || {
        e.get("pg").unwrap().last_error.is_empty()
    });
    assert!(settled.await, "ready after all");
    assert_eq!(pg.begun(), 2);
    assert!(e.wake("pg", Cause::Command).await.is_ok());
    assert_eq!(pid_of(&e, "pg"), pid);
    e.shutdown().await;
    assert!(all_gone(&[pid]).await);
}

/// One that is late takes connections from then on, so what is to be done before that is done first there too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_connection_goes_to_a_late_one_before_what_is_done_before_serving() {
    let d = Dir::new("late-serving");
    let pg = Owned::new(Some(Late {
        why: WHY.into(),
        setting_up: true,
    }));
    let e = Engine::builder("t", d.path())
        .service(Service::planned("pg", pg.clone()))
        .build()
        .unwrap();
    pg.gate.send_replace(false);
    let wake = || {
        let e = e.clone();
        tokio::spawn(async move { e.wake("pg", Cause::Connection).await })
    };
    let first = wake();
    assert!(eventually(Duration::from_secs(5), || pg.begun() == 1).await);
    let second = wake();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!first.is_finished() && !second.is_finished());
    pg.gate.send_replace(true);
    for w in [first, second] {
        assert!(matches!(w.await.unwrap(), Err(Error::Timeout(_))));
    }
    assert!(e.wake("pg", Cause::Connection).await.is_ok());
    e.shutdown().await;
}

/// What is to be done in it once it is ready is done before anybody who waits for the start hears that it is over, and
/// at each start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn whoever_waits_for_a_start_hears_after_what_is_done_before_serving() {
    let d = Dir::new("before-serving");
    let pg = Owned::new(None);
    let e = Engine::builder("t", d.path())
        .service(Service::planned("pg", pg.clone()))
        .build()
        .unwrap();
    pg.gate.send_replace(false);
    let wakes: Vec<_> = [Cause::Connection, Cause::Command]
        .into_iter()
        .map(|cause| {
            let e = e.clone();
            tokio::spawn(async move { e.wake("pg", cause).await })
        })
        .collect();
    assert!(eventually(Duration::from_secs(5), || pg.begun() == 1).await);
    // One that comes while it is being done waits too.
    let late = {
        let e = e.clone();
        tokio::spawn(async move { e.wake("pg", Cause::Connection).await })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!late.is_finished() && wakes.iter().all(|w| !w.is_finished()));
    pg.gate.send_replace(true);
    for w in wakes.into_iter().chain([late]) {
        assert!(w.await.unwrap().is_ok());
    }
    assert!(e.wake("pg", Cause::Connection).await.is_ok());
    assert_eq!(pg.begun(), 1);
    e.stop("pg", Cause::Command).await.unwrap();
    assert!(e.wake("pg", Cause::Connection).await.is_ok());
    assert_eq!(pg.begun(), 2);
    // A stop does not wait for it.
    e.stop("pg", Cause::Command).await.unwrap();
    pg.gate.send_replace(false);
    let cut = {
        let e = e.clone();
        tokio::spawn(async move { e.wake("pg", Cause::Connection).await })
    };
    assert!(eventually(Duration::from_secs(5), || pg.begun() == 3).await);
    e.stop("pg", Cause::Command).await.unwrap();
    assert!(cut.await.unwrap().is_err());
    e.shutdown().await;
}
