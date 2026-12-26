//! What must not be up at all (`doze off`, and what a backup or a restore keeps still) asked for while the container is
//! still being put to sleep: its instance counts as up until its process is gone, and nobody woke it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::reset_tests::*;
use crate::hold::Held;
use crate::{Daemon, StackInfo};
use doze_engine::stack::{BoxFuture, Endpoint, PlanCtx, Planned, Planner};
use doze_engine::{Cause, Engine, Service};
use doze_module_proto::msg::run::{Plan, Process};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// db's process: told to stop, it writes `told`, and is gone once there is `go`.
#[derive(Debug)]
struct Slow(PathBuf);

impl Planner for Slow {
    fn plan<'a>(&'a self, _ctx: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        let does = "trap 'touch told; while [ ! -e go ]; do sleep 0.02; done; exit 0' TERM; \
                    touch up; while :; do sleep 0.02; done";
        let process = Process {
            name: "db".into(),
            program: "/bin/sh".into(),
            args: vec!["-c".into(), does.into()],
            env: Default::default(),
            dir: Some(self.0.to_string_lossy().into_owned()),
            after: Vec::new(),
            ready: None,
            hooks: Vec::new(),
            stop: None,
            stop_grace_ms: Some(20_000),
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
}

fn stack(dir: &Path) -> (Daemon, Engine) {
    let p = planner(dir, DB);
    let e = Engine::builder("shop", dir.join("home/projects/shop"))
        .home(dir.join("home"))
        .state_file(state_of(&p))
        .service(Service::planned("db", Arc::new(Slow(dir.to_owned()))))
        .build()
        .unwrap();
    let sock = dir.join("a.sock");
    let d = Daemon::at(e.clone(), Default::default(), StackInfo::default(), sock)
        .with_containers(crate::container::Containers::new(vec![p]));
    (d, e)
}

fn phase(phase: &str) -> Value {
    let mut db = made(OURS, "shop-db", &ours());
    db["ok"]["container"]["phase"] = phase.into();
    db
}

async fn until(what: impl Fn() -> bool) {
    let waits = async {
        while !what() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), waits)
        .await
        .unwrap();
}

/// Who asks for it.
#[derive(Debug, Clone, Copy)]
enum Who {
    Off,
    Backup,
    Restore,
}

async fn asks(d: Daemon, who: Who) -> Result<(), String> {
    let holds = |replaces| {
        let d = d.clone();
        async move {
            let by = ("doze, pid 7", "");
            let held = Held::take(&d, &["db".to_owned()], replaces, by).await?;
            held.put_back(&d).await;
            Ok(())
        }
    };
    match who {
        Who::Off => crate::unary::off(&d, "db", true)
            .await
            .map_err(|e| e.to_string()),
        Who::Backup => holds(false).await,
        Who::Restore => holds(true).await,
    }
}

/// It is stopped in the engine, and who asked is not told that it "is still asleep".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_to_be_off_is_stopped_while_it_is_still_put_to_sleep() {
    for who in [Who::Off, Who::Backup, Who::Restore] {
        let s = Scratch::new(&format!("stopping-{who:?}"));
        let (d, e) = stack(&s.0);
        let fake = start(
            &s.0,
            &[
                always("container.inspect", &phase("asleep")),
                always("volume.list", &volumes(&[data(&[OURS])])),
                always("container.stop", &done()),
                always("container.remove", &done()),
            ],
        );
        e.wake("db", Cause::Command).await.unwrap();
        until(|| s.0.join("up").exists()).await;
        let sleeps = {
            let e = e.clone();
            tokio::spawn(async move { e.stop("db", Cause::Command).await })
        };
        until(|| s.0.join("told").exists()).await;
        fake.hold("container.stop");
        let asked_for = tokio::spawn(asks(d.clone(), who));
        tokio::time::sleep(Duration::from_millis(200)).await;
        std::fs::write(s.0.join("go"), "").unwrap();
        until(|| !asked(&fake, "container.stop").is_empty() || asked_for.is_finished()).await;
        fake.answer(&always("container.inspect", &phase("exited")))
            .unwrap();
        fake.let_go("container.stop");
        assert_eq!(asked_for.await.unwrap(), Ok(()), "{who:?}");
        assert_eq!(asked(&fake, "container.stop").len(), 1, "{who:?}");
        sleeps.await.unwrap().unwrap();
        e.shutdown().await;
    }
}
