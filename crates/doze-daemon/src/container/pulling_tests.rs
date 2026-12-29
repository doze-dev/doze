//! Images whose registry never answers, and containers that are never ready, on a daemon's own runtime: what they keep
//! others from is counted here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::ends_tests::engine_with;
use super::reset_after_start_tests::never_started;
use super::reset_tests::*;
use super::*;
use doze_containers_client::fake::FakeEngine;
use doze_control::{Op, Request};
use doze_engine::Engine;
use doze_engine::ready::Readiness;
use serde_json::json;
use std::time::Duration;

/// At once, on a computer with much else to do: what is in the way in these tests stays there for good.
const SOON: Duration = Duration::from_secs(5);

/// `slow` blocks whose image no registry answers for, and `here`, whose image the engine has.
struct Scene {
    slow: Vec<Arc<ContainerPlanner>>,
    here: Arc<ContainerPlanner>,
    engine: Engine,
    fake: FakeEngine,
    _s: Scratch,
}

fn scene(tag: &str, slow: usize) -> Scene {
    let s = Scratch::new(tag);
    let block =
        |name: &str, image: &str| format!("container \"{name}\" {{\n  image = \"{image}\"\n}}\n");
    let names: Vec<String> = (0..slow).map(|n| format!("slow{n}")).collect();
    let blocks: String = names.iter().map(|n| block(n, "nowhere:1")).collect();
    let src = format!("stack = \"shop\"\n{blocks}{}", block("here", "postgres:17"));
    let path = s.0.join("shop/doze.hcl").to_string_lossy().into_owned();
    let home = s.0.join("home").to_string_lossy().into_owned();
    let env = std::collections::BTreeMap::from([("DOZE_HOME".to_owned(), home)]);
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(&src, &path, o, false)
    })
    .unwrap();
    let planner = |name: &str| {
        let p = ContainerPlanner::new(&cfg, cfg.instance(name).unwrap(), "doze".into()).unwrap();
        Arc::new(ContainerPlanner {
            socket: s.0.join("run/engine.sock"),
            ..p
        })
    };
    let digest = format!("sha256:{}", "b".repeat(64));
    let images = json!({"ok": {"images": [{"digest": digest, "references": ["postgres:17"],
        "platform": {"os": "linux", "architecture": HERE}, "unique_bytes": 1, "shared_bytes": 0, "pulled_ms": 1}]}});
    let silent = |op: &str| json!({"on": op, "repeat": true, "frames": []}).to_string();
    let fake = start(
        &s.0,
        &[
            always(
                "container.inspect",
                &fault("not-found", "no such container"),
            ),
            always("image.list", &images),
            silent("image.pull"),
            silent("container.ready"),
            always("volume.list", &volumes(&[])),
            always("container.create", &never_started()),
        ],
    );
    let engine = Engine::builder("shop", &cfg.data_dir)
        .home(&cfg.home)
        .build()
        .unwrap();
    Scene {
        slow: names.iter().map(|n| planner(n)).collect(),
        here: planner("here"),
        engine,
        fake,
        _s: s,
    }
}

/// The daemon's own runtime (`entry.rs`). It is let go without waiting for what never ends.
fn on_the_daemons<F: Future>(work: F) -> F::Output {
    struct LetGo(Option<tokio::runtime::Runtime>);
    impl Drop for LetGo {
        fn drop(&mut self) {
            self.0.take().unwrap().shutdown_background();
        }
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(4)
        .enable_all()
        .build();
    let rt = LetGo(Some(rt.unwrap()));
    rt.0.as_ref().unwrap().block_on(work)
}

impl Scene {
    fn pulls(&self) -> usize {
        self.fake
            .ops()
            .iter()
            .filter(|o| *o == "image.pull")
            .count()
    }

    async fn pulling(&self, n: usize) {
        for _ in 0..500 {
            if self.pulls() >= n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{} of {n} pulls", self.pulls());
    }

    /// Another project's work: a look on a blocking thread, and the start of a container whose image is there.
    async fn others_go_on(&self) {
        let look = tokio::task::spawn_blocking(|| ());
        assert!(
            tokio::time::timeout(SOON, look).await.is_ok(),
            "no thread for a look"
        );
        let ctx = self.engine.ctx_for("here");
        let planned = tokio::time::timeout(SOON, self.here.plan(&ctx)).await;
        assert_eq!(
            planned
                .expect("no thread for a start")
                .unwrap()
                .plan
                .processes
                .len(),
            1
        );
    }
}

/// More of them than may be pulled at once, each made ready at `up` and woken too: twice as many waits as images.
#[test]
fn images_that_never_come_keep_nobody_else_waiting() {
    for (tag, slow, at_once) in [("pull4", 4, 4), ("pull12", 12, 8)] {
        let s = scene(tag, slow);
        on_the_daemons(async {
            prepare_all(&s.slow);
            for p in &s.slow {
                let (p, ctx) = (p.clone(), s.engine.ctx_for("slow0"));
                tokio::spawn(async move { p.plan(&ctx).await.map(drop) });
            }
            s.others_go_on().await;
            s.pulling(at_once).await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            s.others_go_on().await;
            assert_eq!(
                s.pulls(),
                at_once,
                "each image is asked for once, and no more than so many"
            );
        });
    }
}

/// One who waited while the image was asked for has its answer, and does not ask the registry the same once more.
#[test]
fn a_pull_that_failed_answers_those_who_waited_for_it() {
    let s = scene("pullfails", 1);
    on_the_daemons(async {
        prepare_all(&s.slow);
        s.pulling(1).await;
        let (p, ctx) = (s.slow[0].clone(), s.engine.ctx_for("slow0"));
        let woken = tokio::spawn(async move { p.plan(&ctx).await.map(drop) });
        tokio::time::sleep(Duration::from_millis(100)).await;
        s.fake.hang_up();
        let said = tokio::time::timeout(SOON, woken).await;
        assert!(said.expect("it asked again").unwrap().is_err());
        assert_eq!(s.pulls(), 1);
        // Who comes later asks anew.
        let ctx = s.engine.ctx_for("slow0");
        let again = s.slow[0].plan(&ctx);
        assert!(
            tokio::time::timeout(Duration::from_millis(200), again)
                .await
                .is_err()
        );
        assert_eq!(s.pulls(), 2);
    });
}

/// A start that is given up and made again does not ask for the image again beside the pull that goes on.
#[test]
fn a_start_given_up_leaves_one_pull() {
    let s = scene("pullagain", 1);
    on_the_daemons(async {
        let ctx = s.engine.ctx_for("slow0");
        for _ in 0..12 {
            let start = s.slow[0].plan(&ctx);
            assert!(
                tokio::time::timeout(Duration::from_millis(30), start)
                    .await
                    .is_err()
            );
        }
        s.pulling(1).await;
        assert_eq!(s.pulls(), 1);
        s.others_go_on().await;
    });
}

/// Containers that the engine is still waiting for hold no thread that others need.
#[test]
fn containers_that_are_never_ready_keep_nobody_else_waiting() {
    let s = scene("neverready", 6);
    on_the_daemons(async {
        for p in &s.slow {
            let p = p.clone();
            tokio::spawn(async move { Readiness::wait(&*p).await.map(drop) });
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            s.fake
                .ops()
                .iter()
                .filter(|o| *o == "container.ready")
                .count(),
            6
        );
        s.others_go_on().await;
    });
}

/// Without letting the paused clock go on.
async fn at_once(what: impl Fn() -> bool) {
    let from = std::time::Instant::now();
    while !what() {
        assert!(from.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(1));
        tokio::task::yield_now().await;
    }
}

/// An image that comes slowly is not one that is stuck: whoever waits for the start waits on, past every limit of a step.
#[tokio::test(start_paused = true)]
async fn a_start_waits_for_its_image_for_as_long_as_it_comes() {
    let s = Scratch::new("slowimage");
    let (d, e, _p) = daemon(&s.0, DB);
    let fake = engine_with(&s.0, false);
    let starts = {
        let e = e.clone();
        tokio::spawn(async move { e.wake("db", doze_engine::Cause::Command).await })
    };
    at_once(|| fake.open("image.pull") == 1).await;
    tokio::time::sleep(Duration::from_secs(2 * 3600)).await;
    assert!(!starts.is_finished(), "{:?}", starts.await);
    // Whoever looks sees what it waits for.
    let pulls = async || {
        let r = crate::unary::answer(&d, &Request::op(Op::Status)).await;
        let db = r.instances.into_iter().find(|i| i.name == "db").unwrap();
        db.pulling.map(|p| p.said)
    };
    let said = "pulling postgres:17 · finding it";
    assert_eq!(pulls().await.as_deref(), Some(said));
    // It ends as the pull does.
    let no = fault("internal", "the registry went away");
    fake.push("image.pull", &no);
    let why = starts.await.unwrap().unwrap_err().to_string();
    assert!(why.contains("the registry went away"), "{why}");
    assert_eq!(pulls().await, None);
}

/// No start waits for it, so nothing of the stack moves with it: who follows the stack is told all the same when it begins to
/// come and, above all, when it does no more.
#[test]
fn who_looks_hears_of_an_image_that_no_start_waits_for() {
    let s = scene("told", 1);
    let slow = s.slow.first().unwrap().clone();
    on_the_daemons(async {
        let all = crate::container::Containers::new(vec![slow.clone()]);
        let tells = super::pulling::tell_of_images(&s.engine, &all);
        let mut looks = s.engine.changes();
        let mut heard = async |what: &str, so: bool| {
            let hears = async {
                while slow.pulls().is_some() != so {
                    looks.changed().await.unwrap();
                }
            };
            assert!(
                tokio::time::timeout(4 * SOON, hears).await.is_ok(),
                "nobody is told that it {what}"
            );
        };
        crate::container::prepare_all(&all.now());
        heard("comes", true).await;
        s.pulling(1).await;
        s.fake.hang_up();
        heard("ended", false).await;
        tells.abort();
    });
}

/// Another project's change of the image is pulled beside a start's own pull: when it ends, the start still waits for its own,
/// and that is what who waits is told.
#[test]
fn a_pull_beside_another_leaves_what_is_said_of_it() {
    let s = scene("beside", 2);
    let slow = s.slow.first().unwrap().clone();
    on_the_daemons(async {
        crate::container::prepare_all(&s.slow[..1]);
        s.pulling(1).await;
        let own = slow.pulls().unwrap();
        s.fake
            .answer(&on("image.pull", &fault("internal", "the line went away")))
            .unwrap();
        let (next, of) = (s.slow[1].clone(), slow.clone());
        let ended = doze_os::task::apart("pull", move || next.provide_in_place_of(&of));
        assert!(ended.await.unwrap().is_err());
        assert_eq!(s.pulls(), 2);
        let now = slow
            .pulls()
            .expect("the first one goes on, and nobody says so");
        assert_eq!(now.since, own.since);
    });
}
