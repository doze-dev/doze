//! A reset of a container that is not ready: one still starting, and one that is late and left to run since it may be
//! setting itself up. The person asked for its data to go, so neither is waited for, and nothing of the start is left.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::reset_tests::*;
use super::truth::Heard;
use super::{ContainerPlanner, Seen};
use crate::{Daemon, StackInfo, admin};
use doze_containers_client::fake::FakeEngine;
use doze_engine::ready::{Late, Readiness};
use doze_engine::stack::{BoxFuture, Endpoint, PlanCtx, Planned, Planner};
use doze_engine::{Cause, Engine, Service};
use doze_module_proto::msg::run::{Plan, Process};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// db's planner, but its process is a `sleep`: all else about it, how it is waited for too, is the container's.
#[derive(Debug)]
struct Sleeper(Arc<ContainerPlanner>);

impl Planner for Sleeper {
    fn blocked(&self) -> Option<String> {
        self.0.blocked()
    }

    fn plan<'a>(&'a self, _ctx: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        let process = Process {
            name: "db".into(),
            program: "/bin/sleep".into(),
            args: vec!["600".into()],
            env: Default::default(),
            dir: None,
            after: Vec::new(),
            ready: None,
            hooks: Vec::new(),
            stop: None,
            stop_grace_ms: None,
            notify: false,
        };
        let planned = Planned {
            plan: Plan {
                processes: vec![process],
            },
            endpoint: Endpoint::default(),
            restart: None,
            supervised: false,
            ready_within: Duration::from_secs(30),
        };
        Box::pin(async { Ok(planned) })
    }

    fn readiness(&self) -> Option<&dyn Readiness> {
        self.0.readiness()
    }
}

fn stack(dir: &Path) -> (Daemon, Engine, Arc<ContainerPlanner>) {
    let p = planner(dir, DB);
    let e = Engine::builder("shop", dir.join("home/projects/shop"))
        .home(dir.join("home"))
        .state_file(state_of(&p))
        .idle_timeout(Duration::from_millis(1))
        .service(Service::planned("db", Arc::new(Sleeper(p.clone()))))
        .service(task("migrate", "db"))
        .build()
        .unwrap();
    let sock = dir.join("a.sock");
    let d = Daemon::at(e.clone(), Default::default(), StackInfo::default(), sock)
        .with_containers(crate::container::Containers::new(vec![p.clone()]));
    (d, e, p)
}

/// An engine whose db is `state` when it is asked, and that does a reset.
fn engine(dir: &Path, state: &str) -> FakeEngine {
    let mut ready = made(OURS, "shop-db", &ours());
    ready["ok"]["container"]["phase"] = "running".into();
    ready["ok"]["container"]["ready"] = json!({"state": state, "probe": "port 5432", "within_ms": 1000, "why": "port 5432 does not listen"});
    let had = volumes(&[data(&[OURS])]);
    start(
        dir,
        &[
            always("container.ready", &ready),
            always("container.inspect", &made(OURS, "shop-db", &ours())),
            // Before the start, for the plan, and for the reset.
            on("volume.list", &had),
            on("volume.list", &had),
            on("volume.list", &had),
            always("volume.list", &volumes(&[])),
            always("container.stop", &done()),
            always("container.remove", &done()),
            always("volume.remove", &done()),
        ],
    )
}

/// db as after any reset: in the run, at rest, with nothing said of a start.
fn at_rest(e: &Engine, p: &ContainerPlanner) {
    let i = e.get("db").unwrap();
    assert!(!i.off && !i.state.running(), "{i:?}");
    assert_eq!(i.last_error, "");
    assert_eq!(p.said(), Heard::from(Seen::Gone));
}

/// Late, and at its first start as far as the engine knows: no idle rule may stop it for an hour, and a reset does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_late_container_is_reset_and_no_longer_late() {
    let s = Scratch::new("late");
    let (d, e, p) = stack(&s.0);
    let fake = engine(&s.0, "not-ready");
    p.heard(Heard {
        seen: Seen::Late,
        late: Some(Late {
            why: "port 5432 does not listen".into(),
            setting_up: true,
        }),
        ..Heard::default()
    });
    let why = e.wake("db", Cause::Command).await.unwrap_err().to_string();
    assert!(why.contains("does not listen"), "{why}");
    assert!(
        e.get("db").unwrap().state.running(),
        "it was not left to run"
    );
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(removed(&fake), ["shop-db-data"]);
    at_rest(&e, &p);
    drop(fake);
    // The next start is judged for itself.
    let _fake = engine(&s.0, "ready");
    e.wake("db", Cause::Command).await.unwrap();
    assert_eq!(e.get("db").unwrap().last_error, "");
    e.shutdown().await;
}

/// Still starting: the start is given up, who waited hears why, and nothing goes on asking the engine for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_container_still_starting_is_reset_and_its_wait_ends() {
    let s = Scratch::new("starting");
    let (d, e, p) = stack(&s.0);
    let fake = engine(&s.0, "starting");
    let asks = || asked(&fake, "container.ready").len();
    let waiting = {
        let e = e.clone();
        tokio::spawn(async move { e.wake("migrate", Cause::Connection).await })
    };
    let from = std::time::Instant::now();
    while asks() < 3 {
        assert!(from.elapsed().as_secs() < 20, "it never waited");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let r = admin::reset(&d, "db", listed()).await;
    assert!(r.ok, "{}", r.error);
    assert_eq!(removed(&fake), ["shop-db-data"]);
    assert!(waiting.await.unwrap().is_err(), "migrate ran on nothing");
    at_rest(&e, &p);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let before = asks();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(asks(), before, "it is waited for still");
    e.shutdown().await;
}
