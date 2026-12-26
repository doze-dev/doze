//! A project's daemon against a stand-in for the one that runs the shared containers ([`super::super::stand_in`]), over a
//! real socket where a project looks for it, with doze.hcl read as it is and apps that are real processes.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::expect_used,
    clippy::panic
)]

use super::*;
use crate::Daemon;
use crate::front::{Front, Fronted};
use crate::share::Told;
use crate::share::moved::Waiting;
use crate::share::stand_in::{NAME, StandIn};
use doze_engine::stack::When;
use doze_engine::tasks::TaskSpec;
use doze_engine::{Cause, Engine, ProcessSpec, Service};
use doze_module_proto::msg::instance::{Address, Listener, Transport};
use doze_module_proto::network::MAIN;
use std::path::Path;

const SECRET: &str = "s3cret-of-the-shop";

fn hcl(shared: bool) -> String {
    let shared = if shared { "  shared = true\n" } else { "" };
    format!(
        "stack = \"shop\"\ndefaults {{\n  names = false\n}}\ncontainer \"db\" {{\n  image = \"postgres:18\"\n  port = 5432\n{shared}  env = {{ POSTGRES_PASSWORD = \"{SECRET}\" }}\n}}\n"
    )
}

/// The daemon for shared containers of a doze home, and the project `shop` that uses its `postgres-18`: `migrate` writes a
/// line in `ran` each time and needs `db`, `api` needs both, `web` needs nothing.
struct World {
    hidden: Option<StandIn>,
    dir: PathBuf,
    d: Daemon,
    watch: tokio::task::JoinSet<()>,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn env(dir: &Path) -> BTreeMap<String, String> {
    // The machine leads names here.
    BTreeMap::from([
        ("DOZE_HOME".into(), dir.to_string_lossy().into_owned()),
        ("DOZE_ZONE".into(), "on".into()),
    ])
}

fn socket(dir: &Path) -> PathBuf {
    crate::ctl::RunDir::of(doze_projects::shared::key(dir).dir()).socket()
}

/// Nothing here may start a daemon: it is there already, or is not to be.
fn joins(dir: &Path) -> Joins {
    Joins::new(&env(dir), dir.join("no-such-doze"), "dev").unwrap()
}

/// `shop`'s doze.hcl, read as its daemon reads it.
fn read(dir: &Path, joins: &Joins) -> Config {
    read_as(dir, joins, &hcl(true))
}

fn read_as(dir: &Path, joins: &Joins, src: &str) -> Config {
    let path = dir.join("doze.hcl");
    std::fs::write(&path, src).unwrap();
    let path = path.to_string_lossy();
    crate::entry::load(&path, "0.0.0", &doze_config::NoModules, env(dir), joins).unwrap()
}

/// An app that takes two seconds to end.
fn slow(dir: &Path) -> ProcessSpec {
    let run = "trap 'sleep 2; exit 0' TERM; : > slow-is-up; while :; do sleep 0.1; done";
    ProcessSpec::new(["/bin/sh", "-c", run], dir)
}

fn told(dir: &Path, cfg: &Config) -> Told {
    let run = crate::ctl::RunDir::of(&dir.join("state"));
    std::fs::create_dir_all(run.path()).unwrap();
    Told::of(&run, cfg).unwrap()
}

/// Another block that shares the same container.
fn block(name: &str) -> String {
    format!(
        "container \"{name}\" {{\n  image = \"postgres:18\"\n  port = 5432\n  shared = true\n  env = {{ POSTGRES_PASSWORD = \"{SECRET}\" }}\n}}\n"
    )
}

fn shop(dir: &Path) -> (Daemon, Hidden, Told) {
    let joins = joins(dir);
    let cfg = read(dir, &joins);
    let db = joins.share(cfg.instance("db").unwrap()).unwrap();
    let app = |name: &str| {
        Service::process(
            name,
            ProcessSpec::new(["/bin/sh", "-c", "exec sleep 600"], dir),
        )
    };
    let migrate = TaskSpec::new(["/bin/sh", "-c", "echo ran >> ran"], dir);
    let e = Engine::builder("shop", dir.join("state"))
        .service(Service::outside("db", db))
        .service(Service::task("migrate", migrate).needs("db"))
        .service(app("api").needs_when("db", When::Healthy).needs("migrate"))
        .service(app("web"))
        .service(Service::process("slow", slow(dir)).needs_when("db", When::Healthy))
        .build()
        .unwrap();
    let hidden = joins.hidden().clone();
    let told = told(dir, &cfg);
    let info = crate::StackInfo::default();
    let uses = joins.uses();
    let label = |s: &Arc<Share>| crate::Labels {
        endpoint: s.address().into(),
        ..crate::Labels::default()
    };
    let labels = uses.iter().map(|(n, s)| (n.clone(), label(s))).collect();
    let d = Daemon::at(e, labels, info, dir.join("shop.sock")).with_uses(uses);
    (d, hidden, told)
}

fn watched(d: &Daemon, hidden: Hidden, told: Told) -> tokio::task::JoinSet<()> {
    crate::share::again::watch(d, hidden, told).0
}

/// The test's own `n` is all its folder is called: a socket's path has to fit in 103 bytes, and a Mac's temporary folder
/// takes half of them.
fn folder(n: u8) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("{n}{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn world(n: u8, set: impl FnOnce(&StandIn)) -> World {
    let dir = folder(n);
    let hidden = StandIn::at(&socket(&dir));
    set(&hidden);
    let (d, at, told) = tokio::task::block_in_place(|| shop(&dir));
    World {
        hidden: Some(hidden),
        watch: watched(&d, at, told),
        dir,
        d,
    }
}

struct Mute {
    state: Arc<Mutex<crate::share::stand_in::State>>,
    _lock: std::fs::File,
}

impl World {
    fn hidden(&self) -> &StandIn {
        self.hidden.as_ref().unwrap()
    }

    /// The daemon for shared containers is there, for it has its lock, and answers nobody until [`World::answers`].
    fn goes_mute(&mut self) -> Mute {
        let hidden = self.hidden.take().unwrap();
        let run = crate::ctl::RunDir::of(doze_projects::shared::key(&self.dir).dir());
        Mute {
            state: hidden.state.clone(),
            _lock: crate::entry::daemon_lock(&run).unwrap(),
        }
    }

    fn answers(&mut self, mute: &Mute) {
        self.hidden = Some(StandIn::with(&socket(&self.dir), mute.state.clone()));
    }

    fn running(&self, name: &str) -> bool {
        self.d.engine().get(name).unwrap().state.running()
    }

    fn pid(&self, name: &str) -> u32 {
        self.d.engine().get(name).unwrap().pid
    }

    fn migrated(&self) -> usize {
        let ran = std::fs::read_to_string(self.dir.join("ran")).unwrap_or_default();
        ran.lines().count()
    }

    async fn wake(&self, name: &str) -> Result<(), String> {
        let woken = self.d.engine().wake(name, Cause::Command).await;
        woken.map(drop).map_err(|e| e.to_string())
    }

    async fn until(&self, what: &str, ok: impl Fn() -> bool) {
        for _ in 0..600 {
            if ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("{what}");
    }

    async fn end(self) {
        self.d.engine().shutdown().await;
    }
}

/// Settings go over once, as doze.hcl is read; the value of a variable is in nothing that is shown or written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_is_asked_for_by_name_and_no_value_is_shown() {
    let w = world(1, |_| {});
    assert_eq!(w.hidden().now().asked[0], "share.join settings");
    w.wake("api").await.unwrap();
    assert_eq!(w.migrated(), 1);
    let asked = w.hidden().now().asked.clone();
    assert!(
        asked[1..].iter().all(|a| !a.ends_with("settings")),
        "{asked:?}"
    );
    assert!(asked.contains(&"share.ready".to_owned()));
    let status = crate::unary::answer(&w.d, &Request::op(Op::Status)).await;
    let db = status.instances.iter().find(|i| i.name == "db").unwrap();
    assert_eq!(
        (db.state.as_str(), db.shared.as_str(), db.address.as_str()),
        ("shared", NAME, "127.0.0.1:5432")
    );
    let shown = format!(
        "{} {:?}",
        serde_json::to_string(&status).unwrap(),
        w.d.inner.uses
    );
    assert!(!shown.contains(SECRET), "{shown}");
    assert!(!holds(&w.dir.join("state"), SECRET), "written to disk");
    // It holds other projects' data too: neither the plan nor the reset is this project's.
    let reset = Request::reset("db", Some(vec!["shared.postgres-18".into()]));
    let plan = Request {
        db: "db".into(),
        ..Request::op(Op::ResetPlan)
    };
    for req in [plan, reset] {
        let no = crate::unary::answer(&w.d, &req).await;
        assert!(!no.ok && no.reset.is_none(), "{no:?}");
        assert!(no.error.contains("doze containers"), "{no:?}");
    }
    w.end().await;
}

fn holds(dir: &Path, secret: &str) -> bool {
    std::fs::read_dir(dir).unwrap().flatten().any(|e| {
        let path = e.path();
        match path.is_dir() {
            true => holds(&path, secret),
            false => std::fs::read(&path)
                .is_ok_and(|b| b.windows(secret.len()).any(|w| w == secret.as_bytes())),
        }
    })
}

/// The promise: what was awake is stopped before anything goes through to the new data, and starts again after its task.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn new_data_stops_the_apps_first_and_runs_the_task_before_them() {
    let w = world(2, |_| {});
    w.wake("api").await.unwrap();
    w.wake("web").await.unwrap();
    let (api, web) = (w.pid("api"), w.pid("web"));
    w.hidden().now().watched = Some(api);
    w.hidden().renew("two");
    w.hidden().quiet(1).await;
    assert!(
        !w.hidden().now().alive_at_quiet,
        "quiet was said of an app that runs"
    );
    w.until("api runs again", || w.running("api") && w.pid("api") != api)
        .await;
    assert_eq!(w.migrated(), 2);
    assert_eq!(w.pid("web"), web, "it does not use the database");
    assert!(w.hidden().now().quiet.iter().all(|d| d == "two"));
    w.end().await;
}

/// The container with the new data is not ready for a while. What was stopped for that data is not given up: it starts when
/// the container is ready, with its task first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn apps_stopped_for_new_data_start_when_a_late_container_is_ready() {
    let w = world(41, |_| {});
    w.wake("api").await.unwrap();
    w.hidden().now().late = true;
    w.hidden().renew("two");
    w.hidden().quiet(1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!w.running("api") && w.migrated() == 1);
    w.hidden().now().late = false;
    w.until("api runs again", || w.running("api")).await;
    assert_eq!(w.migrated(), 2);
    w.end().await;
}

/// What was asleep stays asleep, and its task runs at the next start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn new_data_wakes_nothing_that_was_asleep() {
    let w = world(3, |_| {});
    w.wake("api").await.unwrap();
    w.d.engine().stop("api", Cause::Command).await.unwrap();
    w.hidden().renew("two");
    w.hidden().quiet(1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!w.running("api"));
    assert_eq!(w.migrated(), 1);
    w.wake("api").await.unwrap();
    assert_eq!(w.migrated(), 2);
    w.end().await;
}

/// A daemon that comes back with the same data has nothing new to say: nothing is stopped, and no task runs again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_data_again_stops_nothing() {
    let mut w = world(4, |_| {});
    w.wake("api").await.unwrap();
    let api = w.pid("api");
    let state = w.hidden().state.clone();
    // The next one has the lock already: one that were gone would be started here, which this world cannot.
    let next = w.goes_mute();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let joins = |s: &StandIn| s.now().asked.iter().filter(|a| *a == "share.join").count();
    let before = state.lock().unwrap().asked.len();
    w.answers(&next);
    w.until("it was asked again", || {
        w.hidden().now().asked.len() > before
    })
    .await;
    assert!(joins(w.hidden()) > 0);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(w.pid("api"), api);
    assert_eq!(w.migrated(), 1);
    w.end().await;
}

/// The answer was lost with the daemon it was given to: the next one still waits for this project, and is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn it_is_quiet_again_for_the_next_daemon() {
    let mut w = world(5, |_| {});
    w.wake("api").await.unwrap();
    w.hidden().renew("two");
    w.hidden().quiet(1).await;
    let state = w.hidden().state.clone();
    drop(w.hidden.take());
    let told = {
        let mut s = state.lock().unwrap();
        s.shut = true;
        s.quiet.len()
    };
    w.hidden = Some(StandIn::with(&socket(&w.dir), state));
    w.hidden().quiet(told + 1).await;
    w.until("api runs", || w.running("api")).await;
    assert_eq!(w.migrated(), 2, "once for each data");
    w.end().await;
}

/// Refused between the check and the start: the rest of the project is there, and the block says why it is not. It is asked
/// for again at each start of what needs it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_is_refused_keeps_nothing_else_down() {
    let w = world(6, |s| s.now().differs = true);
    w.wake("web").await.unwrap();
    let e = w.wake("api").await.unwrap_err();
    for word in ["blog", "TZ", "other settings", "shared_name"] {
        assert!(e.contains(word), "{word}: {e}");
    }
    assert!(!e.contains(SECRET), "{e}");
    let status = crate::unary::answer(&w.d, &Request::op(Op::Status)).await;
    let db = status.instances.iter().find(|i| i.name == "db").unwrap();
    assert!(
        db.last_error.contains("other settings"),
        "{}",
        db.last_error
    );
    assert_eq!((db.address.as_str(), db.shared.as_str()), ("", NAME));
    assert!(w.running("web"));
    assert_eq!(w.migrated(), 0);
    w.hidden().now().differs = false;
    w.wake("api").await.unwrap();
    assert_eq!(w.migrated(), 1);
    w.end().await;
}

/// Its record was lost: the project joins as it did at its start, with its settings.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_daemon_that_forgot_the_project_is_asked_as_at_a_start() {
    let w = world(7, |_| {});
    w.hidden().now().forgot = true;
    w.hidden().now().asked.clear();
    w.wake("api").await.unwrap();
    let asked = w.hidden().now().asked.clone();
    assert!(
        asked.contains(&"share.join settings".to_owned()),
        "{asked:?}"
    );
    let told = w.hidden().now().address.clone();
    assert_eq!(w.hidden().now().was, told, "and says where it was");
    w.end().await;
}

/// The next daemon has no record of it and refuses it: that is said, and not that it is on its way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refusal_by_a_daemon_that_forgot_the_project_is_in_the_view() {
    let w = world(45, |_| {});
    let said = || w.d.inner.uses["db"].view(None, None).last_error;
    {
        let mut now = w.hidden().now();
        (now.forgot, now.differs) = (true, true);
    }
    let waiting = Arc::new(Waiting::default());
    waiting.settle(&w.d).await;
    assert!(said().contains("blog"), "{}", said());
    w.hidden().now().differs = false;
    waiting.settle(&w.d).await;
    assert_eq!(said(), "");
    w.end().await;
}

/// At another address, what is awake would go on dialling where it was, whoever is there by now.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_awake_stops_when_it_is_reached_another_way() {
    let w = world(8, |_| {});
    w.wake("api").await.unwrap();
    let waiting = Arc::new(Waiting::default());
    waiting.settle(&w.d).await;
    assert!(w.running("api"), "it is where it was");
    w.hidden().now().address = "127.0.0.1:6000".into();
    waiting.settle(&w.d).await;
    assert!(!w.running("api"));
    let e = w.wake("api").await.unwrap_err();
    assert!(e.contains("Run doze down, then doze up"), "{e}");
    w.end().await;
}

/// Gone or refused, the apps stop; there again, those that were awake are woken, and only those.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_was_stopped_for_want_of_it_is_woken_when_it_is_there_again() {
    let w = world(9, |_| {});
    w.wake("api").await.unwrap();
    let waiting = Arc::new(Waiting::default());
    waiting.absent(&w.d, "it is gone").await;
    waiting.absent(&w.d, "it is still gone").await;
    assert!(!w.running("api"));
    waiting.settle(&w.d).await;
    w.until("api runs again", || w.running("api")).await;
    w.d.engine().stop("api", Cause::Command).await.unwrap();
    waiting.settle(&w.d).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!w.running("api"), "a person stopped it");
    w.end().await;
}

/// `api` stopped for want of the container, and its start tried in the moment when the next daemon is gone too.
async fn failed_in_the_gap(
    n: u8,
) -> (
    World,
    Arc<Waiting>,
    Arc<Mutex<crate::share::stand_in::State>>,
) {
    let mut w = world(n, |_| {});
    // Only this test wakes and stops anything.
    w.watch.abort_all();
    w.wake("api").await.unwrap();
    let waiting = Arc::new(Waiting::default());
    waiting.absent(&w.d, "it is gone").await;
    let state = w.hidden().state.clone();
    drop(w.hidden.take());
    waiting.wake(&w.d, "db");
    let share = w.d.inner.uses["db"].clone();
    w.until("a start failed", || share.may_pass()).await;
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
    w.hidden = Some(StandIn::with(&socket(&w.dir), state));
    waiting.settle(&w.d).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!w.running("api"));
    w.end().await;
}

/// Other settings stay other settings until somebody changes a file: it is asked once, and at the next start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_refused_for_its_settings_is_not_tried_for_ever() {
    let w = world(49, |_| {});
    w.wake("api").await.unwrap();
    let waiting = Arc::new(Waiting::default());
    waiting.absent(&w.d, "it is gone").await;
    {
        let mut now = w.hidden().now();
        (now.forgot, now.differs) = (true, true);
        now.asked.clear();
    }
    waiting.wake(&w.d, "db");
    let asked = || {
        let now = w.hidden().now();
        now.asked
            .iter()
            .filter(|a| *a == "share.join settings")
            .count()
    };
    w.until("it was asked for", || asked() > 0).await;
    // Longer than the first pause.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(asked(), 1);
    assert!(!w.running("api"));
    w.hidden().now().differs = false;
    w.wake("api").await.unwrap();
    w.end().await;
}

/// Its names are told once, and a project that shares nothing any more says so once, to a daemon that runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_names_it_uses_are_told_and_the_last_one_let_go() {
    let w = world(10, |_| {});
    w.until("it was told", || !w.hidden().now().kept.is_empty())
        .await;
    assert_eq!(w.hidden().now().kept, [vec![NAME.to_owned()]]);
    let run = crate::ctl::RunDir::of(&w.dir.join("state"));
    let file = run.path().join("shares-told.json");
    w.until("it is written down", || file.exists()).await;
    let path = w.dir.join("doze.hcl").to_string_lossy().into_owned();
    let without = crate::entry::with_options("0.0.0", &doze_config::NoModules, env(&w.dir), |o| {
        doze_config::parse(&hcl(false), &path, o, true)
    })
    .unwrap();
    let hidden = joins(&w.dir).hidden().clone();
    let told = Told::of(&run, &without).unwrap();
    assert!(told.owed());
    told.goodbye(&hidden).await;
    assert_eq!(w.hidden().now().kept.last(), Some(&Vec::new()));
    assert!(!file.exists());
    let never = Told::of(&run, &without).unwrap();
    assert!(!never.owed(), "it has nothing to say");
    w.end().await;
}

/// The door is shut as the project starts: it says at once that nothing of it runs, and the start does not wait it out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_while_the_door_is_shut_is_quiet_first() {
    let w = world(12, |s| s.renew("two"));
    let woken = tokio::time::timeout(Duration::from_secs(10), w.wake("api")).await;
    woken.expect("it waited for itself").unwrap();
    assert_eq!(w.migrated(), 1);
    assert!(w.hidden().now().quiet.iter().all(|d| d == "two"));
    w.end().await;
}

/// The daemon that runs the container may say that it waits before the task that answers has run at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_said_before_the_answering_task_runs_is_answered() {
    let mut w = world(40, |s| s.renew("two"));
    // Nobody else answers.
    w.watch.shutdown().await;
    w.hidden().now().quiet.clear();
    w.hidden().renew("three");
    let uses = &w.d.inner.uses;
    let one = crate::share::renewed::by_name(uses.values()).remove(0);
    let answers = crate::share::renewed::keep_up(w.d.clone(), one, Arc::default());
    let said = super::super::stand_in::view(&w.hidden().now());
    crate::share::renewed::hear(uses.values(), &[said]);
    w.watch.spawn(answers);
    w.hidden().quiet(1).await;
    assert_eq!(w.hidden().now().quiet, ["three"]);
    w.end().await;
}

/// It could not be told that the project is quiet, and it still waits for that: it is told as soon as it answers, though it
/// does not ask again. What was stopped runs again then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_is_there_and_does_not_answer_is_told_later() {
    let mut w = world(42, |_| {});
    w.wake("api").await.unwrap();
    // Nobody else answers or hears.
    w.watch.shutdown().await;
    w.hidden().renew("two");
    w.hidden().now().quiet.clear();
    let said = super::super::stand_in::view(&w.hidden().now());
    let mute = w.goes_mute();
    let one = crate::share::renewed::by_name(w.d.inner.uses.values()).remove(0);
    let answers = crate::share::renewed::keep_up(w.d.clone(), one, Arc::default());
    crate::share::renewed::hear(w.d.inner.uses.values(), &[said]);
    w.watch.spawn(answers);
    w.until("api was stopped", || !w.running("api")).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!w.running("api") && mute.state.lock().unwrap().quiet.is_empty());
    w.answers(&mute);
    w.hidden().quiet(1).await;
    assert_eq!(w.hidden().now().quiet, ["two"]);
    w.until("api runs again", || w.running("api")).await;
    assert_eq!(w.migrated(), 2);
    w.end().await;
}

/// It is there and does not say where the container is: it is asked until it does, or is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_is_there_and_does_not_answer_is_asked_again() {
    let mut w = world(43, |_| {});
    w.wake("api").await.unwrap();
    w.watch.shutdown().await;
    for comes_back in [true, false] {
        let waiting = Arc::new(Waiting::default());
        waiting.absent(&w.d, "it is not back").await;
        assert!(!w.running("api"));
        let mute = w.goes_mute();
        let settles = tokio::spawn({
            let (waiting, d) = (waiting.clone(), w.d.clone());
            async move { waiting.settle(&d).await }
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!settles.is_finished(), "it gave up on one that is there");
        if comes_back {
            w.answers(&mute);
            w.until("api runs again", || w.running("api")).await;
        } else {
            drop(mute);
        }
        let done = tokio::time::timeout(Duration::from_secs(10), settles).await;
        done.expect("it does not end").unwrap();
    }
    w.end().await;
}

/// Whoever connects to the project as its daemon starts wakes nothing before the daemon that runs the containers has it
/// connected, and so waits for it when the data becomes new. They are not refused: they are taken a moment later.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_connection_wakes_nothing_before_the_project_is_connected_itself() {
    let dir = folder(44);
    let hidden = StandIn::at(&socket(&dir));
    hidden.now().streams_in = Duration::from_millis(900);
    let (d, at, told) = tokio::task::block_in_place(|| shop(&dir));
    let zone = crate::names::Zone::given(&dir, "shop", doze_bind::Addressing::Off);
    let front = Arc::new(Front::open(
        d.engine(),
        Arc::new(zone),
        &[],
        BTreeMap::new(),
    ));
    let web = add(&front, &dir, "web", Transport::Tcp).await;
    let api = add(&front, &dir, "api", Transport::Udp).await;
    let mut begins = Box::pin(crate::share::begin(&d, at, told, &front));
    let _tcp = tokio::net::TcpStream::connect(&web).await.unwrap();
    let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    udp.send_to(b"hi", &api).await.unwrap();
    let up = |n: &str| d.engine().get(n).unwrap().state.running();
    let asleep = |n: &str| d.engine().get(n).unwrap().state == doze_engine::State::Reaped;
    let soon = tokio::time::timeout(Duration::from_millis(500), &mut begins).await;
    assert!(soon.is_err(), "it did not wait for the stream");
    assert!(hidden.now().streams == 0 && asleep("web") && asleep("api"));
    let _watch = begins.await;
    assert_eq!(hidden.now().streams, 1);
    for _ in 0..400 {
        if up("web") && up("api") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(up("web") && up("api"), "who waited was not taken");
    d.engine().shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// `name` fronted at a free port, which is what this answers.
async fn add(front: &Front, dir: &Path, name: &str, transport: Transport) -> String {
    let main = Listener {
        name: MAIN.into(),
        transport,
        ..Listener::default()
    };
    let f = Fronted {
        name: name.into(),
        decl: doze_bind::Decl {
            name: name.into(),
            port: Some(doze_engine::ports::free_port().unwrap()),
            routes: false,
            listeners: vec![main],
            default_port: 0,
            page: None,
            written: false,
        },
        app: true,
        localhost: Default::default(),
        domains: Vec::new(),
        cert: String::new(),
        key: String::new(),
        main_backend: Address::Tcp(String::new()),
    };
    front.add(&f, &dir.join("run")).await.unwrap();
    front.endpoint(name).unwrap()
}

/// The project's daemon was not there when the data became new: its next start runs the tasks again, and one with the
/// same data does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_next_start_of_the_project_knows_that_the_data_is_new() {
    let mut w = world(13, |_| {});
    w.wake("api").await.unwrap();
    for (data, ran) in [("one", 1), ("two", 2)] {
        w.watch.shutdown().await;
        w.d.engine().shutdown().await;
        w.hidden().now().data = data.into();
        let (d, at, told) = tokio::task::block_in_place(|| shop(&w.dir));
        (w.watch, w.d) = (watched(&d, at, told), d);
        w.wake("api").await.unwrap();
        assert_eq!(w.migrated(), ran, "{data}");
    }
    w.end().await;
}

/// A check asks the daemon that is there, changes nothing, and starts none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_says_what_differs_and_starts_nothing() {
    let dir = folder(11);
    let path = dir.join("doze.hcl").to_string_lossy().into_owned();
    let two = format!(
        "{}container \"other\" {{\n  image = \"valkey/valkey:9\"\n  port = 6379\n  shared = true\n}}\n",
        hcl(true)
    );
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env(&dir), |o| {
        doze_config::parse(&two, &path, o, true)
    })
    .unwrap();
    let refused = || {
        tokio::task::block_in_place(|| {
            crate::shares::look(&cfg, &dir, dir.join("no-such-doze"), "dev").refusals
        })
    };
    assert_eq!(refused(), [], "nobody has any");
    let s = StandIn::at(&socket(&dir));
    assert_eq!(refused(), []);
    s.now().differs = true;
    let all = refused();
    assert_eq!(all.len(), 2, "each one: {all:?}");
    let r = &all[0];
    let crate::shares::Refusal::Differs { differs, .. } = r else {
        panic!("{r:?}")
    };
    assert_eq!(differs.projects[0].dir, "/code/blog");
    let (said, fix) = (r.to_string(), r.fix());
    assert!(said.contains("blog") && said.contains("TZ"), "{said}");
    assert!(fix.contains("shared_name"), "{fix}");
    assert!(!format!("{said}{fix}{r:?}").contains(SECRET));
    assert!(
        s.now()
            .asked
            .iter()
            .all(|a| a == "share.join settings check")
    );
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Somebody is stopping the app already, and it takes its time: quiet is said when it is gone, not before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_app_that_is_still_ending_is_waited_for() {
    let w = world(14, |_| {});
    w.wake("slow").await.unwrap();
    let slow = w.pid("slow");
    let up = w.dir.join("slow-is-up");
    w.until("slow listens for the signal", || up.exists()).await;
    let e = w.d.engine().clone();
    let stopping = tokio::spawn(async move { e.stop("slow", Cause::Command).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    w.hidden().now().watched = Some(slow);
    w.hidden().renew("two");
    w.hidden().quiet(1).await;
    assert!(!w.hidden().now().alive_at_quiet, "it was still ending");
    stopping.await.unwrap().unwrap();
    w.end().await;
}

/// With names on the project asks for the name, and what it wires its apps with is the address it was told, in every form.
/// With names off it asks for the one on 127.0.0.1. No names service is asked: that daemon says the address.
#[tokio::test(flavor = "multi_thread")]
async fn apps_get_the_address_that_was_told_as_names_are() {
    let dir = folder(15);
    for (names, address) in [
        (true, "postgres-18.shared.doze:5433"),
        (false, "127.0.0.1:41000"),
    ] {
        let hidden = StandIn::at(&socket(&dir));
        crate::lock(&hidden.state).address = address.into();
        let at = "container.db.address";
        let text = hcl(true).replace("names = false", &format!("names = {names}"))
            + &format!(
                "app \"api\" {{\n  run = \"true\"\n  env = {{ AT = {at}, URL = \"pg://${{{at}}}/shop\" }}\n}}\n"
            );
        let path = dir.join("doze.hcl");
        std::fs::write(&path, text).unwrap();
        let home = dir.clone();
        let (cfg, uses) = tokio::task::spawn_blocking(move || {
            let joins = joins(&home);
            let path = path.to_string_lossy();
            let cfg =
                crate::entry::load(&path, "0.0.0", &doze_config::NoModules, env(&home), &joins)
                    .unwrap();
            joins.share(cfg.instance("db").unwrap()).unwrap();
            (cfg, joins.uses())
        })
        .await
        .unwrap();
        let asked = asks(&cfg).unwrap();
        assert_eq!(asked[0].ask.no_names, !names);
        assert_eq!(uses["db"].address(), address);
        let env = format!("{:?}", cfg.instance("api").unwrap());
        assert!(env.contains(&format!("pg://{address}/shop")), "{env}");
        drop(hidden);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two blocks of one doze.hcl that name one container: the project is quiet once the apps of both have stopped, and says so
/// once. `slow` uses the second and takes two seconds to end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_blocks_of_one_container_are_quiet_together() {
    let dir = folder(31);
    let hidden = StandIn::at(&socket(&dir));
    let (d, at, told) = tokio::task::block_in_place(|| {
        let joins = joins(&dir);
        let cfg = read_as(&dir, &joins, &format!("{}{}", hcl(true), block("db2")));
        let share = |b: &str| joins.share(cfg.instance(b).unwrap()).unwrap();
        let app = ProcessSpec::new(["/bin/sh", "-c", "exec sleep 600"], &dir);
        let e = Engine::builder("shop", dir.join("state"))
            .service(Service::outside("db", share("db")))
            .service(Service::outside("db2", share("db2")))
            .service(Service::process("api", app).needs_when("db", When::Healthy))
            .service(Service::process("slow", slow(&dir)).needs_when("db2", When::Healthy))
            .build()
            .unwrap();
        let (at, told) = (joins.hidden().clone(), told(&dir, &cfg));
        let info = crate::StackInfo::default();
        let d = Daemon::at(e, BTreeMap::new(), info, dir.join("shop.sock"));
        (d.with_uses(joins.uses()), at, told)
    });
    let w = World {
        hidden: Some(hidden),
        watch: watched(&d, at, told),
        dir,
        d,
    };
    w.wake("api").await.unwrap();
    w.wake("slow").await.unwrap();
    let up = w.dir.join("slow-is-up");
    w.until("slow listens for the signal", || up.exists()).await;
    let (api, slow) = (w.pid("api"), w.pid("slow"));
    w.hidden().now().watched = Some(slow);
    w.hidden().renew("two");
    w.hidden().quiet(1).await;
    assert!(!w.hidden().now().alive_at_quiet, "slow still runs");
    let again = |n: &str, was: u32| w.running(n) && w.pid(n) != was;
    w.until("both run again", || {
        again("api", api) && again("slow", slow)
    })
    .await;
    assert_eq!(w.hidden().now().quiet, ["two"]);
    w.end().await;
}
