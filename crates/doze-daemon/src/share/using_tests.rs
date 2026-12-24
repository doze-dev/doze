//! A stack's daemon against doze's own for shared containers: the real ops over its real socket, where a stack looks for
//! it, with a container stood in for by a process.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::Daemon;
use crate::share::fake::{Shared, daemon_at, folder};
use crate::share::moved::Waiting;
use doze_config::{Kind, Spec};
use doze_control::{Client, Request, Response};
use doze_engine::stack::When;
use doze_engine::tasks::TaskSpec;
use doze_engine::{Cause, Engine, ProcessSpec, Service, State};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::atomic::Ordering;

/// doze's daemon for shared containers, serving in a doze home of its own, and one stack that uses its `db`.
struct World {
    hidden: Shared,
    serving: crate::Serving,
    dir: PathBuf,
    d: Daemon,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn joins(home: &Path) -> Joins {
    let env = BTreeMap::from([("DOZE_HOME".into(), home.to_string_lossy().into_owned())]);
    // Nothing here may start one: it is there already.
    Joins::new(&env, home.join("no-such-doze"), "dev").unwrap()
}

/// The stack `shop`: `migrate` writes a line in `ran` each time and needs `db`, `api` needs both, `web` needs only `api`.
fn shop(dir: &Path, joins: Joins) -> Daemon {
    let image = SharedImage::read("secret:1").unwrap();
    let who = Who {
        stack: "shop",
        dir: &dir.to_string_lossy(),
        names: false,
    };
    joins.join(who, &image).unwrap();
    let db = joins.part(&Instance {
        kind: Some(Kind::Container),
        name: "db".into(),
        spec: Spec::Shared(image),
        enabled: true,
        ..Instance::default()
    });
    let db = db.unwrap();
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
        .service(app("web").needs("api"))
        .build()
        .unwrap();
    let sock = dir.join("shop.sock");
    Daemon::at(e, BTreeMap::new(), crate::StackInfo::default(), sock).with_uses(joins.parts())
}

/// The test's own `n` is all its folder is called: a socket's path has to fit in 103 bytes, and a Mac's temporary folder
/// takes half of them.
async fn world(tag: &str, n: u8) -> World {
    let dir = std::env::temp_dir().join(format!("{n}{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let run = crate::ctl::RunDir::of(doze_projects::shared::key(&dir).dir());
    let hidden = daemon_at(&folder(&format!("using-{tag}")), run.socket()).await;
    let serving = hidden.d.serve().unwrap();
    let d = shop(&dir, joins(&dir));
    World {
        hidden,
        serving,
        dir,
        d,
    }
}

impl World {
    fn state(&self, name: &str) -> State {
        self.d.engine().get(name).unwrap().state
    }

    fn migrated(&self) -> usize {
        let ran = std::fs::read_to_string(self.dir.join("ran")).unwrap_or_default();
        ran.lines().count()
    }

    async fn reset(&self) -> Response {
        crate::unary::answer(&self.d, &Request::on(Op::Reset, "db")).await
    }

    async fn end(self) {
        self.d.engine().shutdown().await;
        let _ = std::fs::remove_dir_all(&self.dir);
        self.hidden.d.engine().shutdown().await;
        let _ = std::fs::remove_dir_all(&self.hidden.dir);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_wakes_it_and_makes_the_part_and_nothing_before_does() {
    let w = world("start", 1).await;
    assert!(!w.hidden.running("secret-1"), "read, and not woken");
    assert!(w.hidden.ran().is_empty());
    w.d.engine().wake("api", Cause::Command).await.unwrap();
    assert!(w.hidden.running("secret-1"));
    assert_eq!(w.hidden.ran(), ["make STACK=shop"]);
    assert_eq!(w.migrated(), 1);
    w.end().await;
}

/// What a person sees of it: which container and where; never the password, nor a state this daemon does not know.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn its_row_says_which_container_and_no_password() {
    let w = world("row", 2).await;
    w.d.engine().wake("api", Cause::Command).await.unwrap();
    let part = &w.d.inner.uses["db"];
    let status = crate::unary::answer(&w.d, &Request::op(Op::Status)).await;
    let db = status.instances.iter().find(|i| i.name == "db").unwrap();
    assert_eq!(
        (db.state.as_str(), db.shared.as_str(), db.address.as_str()),
        ("shared", "secret:1", part.given.address.as_str())
    );
    let password = part.given.url.split(['@', ':']).nth(2).unwrap().to_owned();
    assert_eq!(password.len(), 32);
    for said in [
        serde_json::to_string(&status).unwrap(),
        format!("{part:?} {:?}", w.d.engine()),
    ] {
        assert!(!said.contains(&password), "{said}");
    }
    let task = std::fs::read_dir(w.dir.join("state")).unwrap();
    assert!(task.count() > 0, "there is a state folder to look in");
    assert!(!holds(&w.dir.join("state"), &password), "written to disk");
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reset_stops_and_wakes_what_uses_it_and_migrates_again() {
    let w = world("reset", 3).await;
    let e = w.d.engine();
    e.wake("web", Cause::Command).await.unwrap();
    w.hidden.ran();
    let pid = |n: &str| e.get(n).unwrap().pid;
    let (api, web) = (pid("api"), pid("web"));
    let r = w.reset().await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(w.hidden.ran(), ["drop STACK=shop", "make STACK=shop"]);
    assert_eq!(w.migrated(), 2, "its tables are made again");
    assert!(w.state("api").running());
    assert_ne!(
        pid("api"),
        api,
        "one that ran on would have the old tables in mind"
    );
    assert_eq!(pid("web"), web, "it does not use the database");
    w.end().await;
}

/// What was asleep stays asleep.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reset_wakes_nothing_that_was_asleep() {
    let w = world("asleep", 4).await;
    let e = w.d.engine();
    e.wake("api", Cause::Command).await.unwrap();
    e.stop("api", Cause::Command).await.unwrap();
    assert!(w.reset().await.ok);
    assert!(!w.state("api").running());
    assert_eq!(w.migrated(), 1);
    e.wake("api", Cause::Command).await.unwrap();
    assert_eq!(w.migrated(), 2);
    w.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_a_reset_that_failed_what_was_stopped_stays_stopped() {
    let w = world("failed", 5).await;
    let e = w.d.engine();
    e.wake("api", Cause::Command).await.unwrap();
    w.hidden.seen.denies.store(true, Ordering::SeqCst);
    let r = w.reset().await;
    assert!(!r.ok);
    assert!(
        r.error.starts_with(
            "the reset of db did not finish: shop's data in the shared secret:1 was not removed: "
        ) && r
            .error
            .ends_with(". api was stopped and stays stopped. Try again: doze reset db"),
        "{}",
        r.error
    );
    assert!(!w.state("api").running());
    w.hidden.seen.denies.store(false, Ordering::SeqCst);
    assert!(w.reset().await.ok, "and it can be tried again");
    e.wake("api", Cause::Command).await.unwrap();
    assert_eq!(w.migrated(), 2);
    w.end().await;
}

/// The password the stack was started with is not the one it has now: its apps would sign in with the wrong one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_part_reached_another_way_than_at_the_start_is_refused() {
    let w = world("moved", 7).await;
    let ask = &w.d.inner.uses["db"].ask;
    let mut other = Client::socket(&w.hidden.d.inner.socket)
        .named("t")
        .dial()
        .unwrap();
    let forget = ShareAsk {
        forget: true,
        ..ask.clone()
    };
    other = tokio::task::spawn_blocking(move || {
        other.share(Op::ShareReset, forget).unwrap();
        other
    })
    .await
    .unwrap();
    drop(other);
    let e = w.d.engine().wake("api", Cause::Command).await.unwrap_err();
    assert!(
        e.to_string()
            .contains("it is not reached as it was when shop started. Run doze down, then doze up"),
        "{e}"
    );
    assert_eq!(w.migrated(), 0);
    w.end().await;
}

/// The one that is awake would go on dialling where it was, whoever is there by now.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_awake_stops_when_its_part_is_reached_another_way() {
    let w = world("away", 8).await;
    let e = w.d.engine();
    e.wake("api", Cause::Command).await.unwrap();
    Waiting::default().settle(&w.d).await;
    assert!(w.state("api").running(), "it is where it was");
    let forget = ShareAsk {
        forget: true,
        ..w.d.inner.uses["db"].ask.clone()
    };
    assert!(w.hidden.call(Op::ShareReset, forget).await.ok);
    Waiting::default().settle(&w.d).await;
    assert!(!w.state("api").running());
    w.end().await;
}

/// Stopped on purpose, it is not started again to be asked, and nothing is stopped for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nobody_is_asked_where_a_part_is_when_the_daemon_is_not_there() {
    let w = world("nobody", 9).await;
    let e = w.d.engine();
    e.wake("api", Cause::Command).await.unwrap();
    let started = w.dir.join("started");
    let doze = w.dir.join("no-such-doze");
    std::fs::write(&doze, format!("#!/bin/sh\n: > '{}'\n", started.display())).unwrap();
    std::fs::set_permissions(&doze, std::fs::Permissions::from_mode(0o755)).unwrap();
    w.serving.stop();
    Waiting::default().settle(&w.d).await;
    assert!(w.state("api").running());
    assert!(!started.exists());
    w.end().await;
}

/// What was awake runs again once the part is where it was, and only that.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_was_stopped_for_want_of_it_is_woken_when_it_is_there_again() {
    let w = world("want", 6).await;
    let e = w.d.engine();
    let waiting = Waiting::default();
    e.wake("api", Cause::Command).await.unwrap();
    waiting.absent(&w.d, "it is gone").await;
    assert!(!w.state("api").running());
    waiting.absent(&w.d, "it is still gone").await;
    waiting.settle(&w.d).await;
    assert!(w.state("api").running());
    e.stop("api", Cause::Command).await.unwrap();
    waiting.settle(&w.d).await;
    assert!(!w.state("api").running(), "a person stopped it");
    w.end().await;
}
