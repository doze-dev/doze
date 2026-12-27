//! A stop that comes while an instance is starting: what runs already is asked to stop and has its grace, as one that is
//! ready has. It may have data open from its first moment.
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // test code

mod common;

use common::*;
use doze_engine::stack::{BoxFuture, Endpoint, PlanCtx, Planned, Planner, Structure};
use doze_engine::{Cause, Engine, ProcessSpec, Service};
use doze_module_proto::msg::instance::Object;
use doze_module_proto::msg::run::{Plan, Process};
use std::sync::Arc;
use std::time::Duration;

/// Never ready (nothing listens on its port); asked to stop, it saves for a second.
fn saver(d: &Dir) -> Vec<String> {
    let line = format!(
        "trap 'sleep 1; echo saved > {0}/saved; exit 0' TERM; echo $$ > {0}/up; while :; do sleep 0.05; done",
        d.path().display()
    );
    vec!["/bin/sh".into(), "-c".into(), line]
}

fn starting(d: &Dir) -> Engine {
    let spec = ProcessSpec::new(saver(d), d.path()).port(1);
    Engine::builder("t", d.path())
        .service(svc("app", spec))
        .build()
        .unwrap()
}

async fn begun(e: &Engine, d: &Dir) -> tokio::task::JoinHandle<String> {
    let e = e.clone();
    let wake = tokio::spawn(async move {
        let woken = e.wake("app", Cause::Command).await;
        woken.err().map(|e| e.to_string()).unwrap_or_default()
    });
    let up = || pid_in(&d.file("up")) > 0;
    assert!(eventually(Duration::from_secs(10), up).await);
    wake
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shutdown_lets_it_save() {
    let d = Dir::new("starting-down");
    let e = starting(&d);
    let wake = begun(&e, &d).await;
    e.shutdown().await;
    assert!(d.file("saved").exists(), "it was killed unasked");
    assert!(all_gone(&[pid_in(&d.file("up"))]).await);
    assert_eq!(wake.await.unwrap(), "app was stopped while it was starting");
}

/// Whoever stops it to change its data goes on once it has gone, and not while it saves.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_comes_back_once_it_has_gone() {
    let d = Dir::new("starting-stop");
    let e = starting(&d);
    let wake = begun(&e, &d).await;
    e.stop("app", Cause::Command).await.unwrap();
    assert!(
        d.file("saved").exists(),
        "it was killed unasked, or still saves"
    );
    assert!(!doze_os::process::alive(pid_in(&d.file("up"))));
    assert!(!d.path().join("run/backend-app.pid").exists());
    wake.await.unwrap();
    e.shutdown().await;
}

/// A module's engine that runs already, whose databases and users are being made: that takes for ever here.
#[derive(Debug)]
struct Provisioning(Vec<String>);

impl Planner for Provisioning {
    fn plan<'a>(&'a self, _: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        let (program, args) = self.0.split_first().unwrap();
        let p = Process {
            name: "main".into(),
            program: program.clone(),
            args: args.to_vec(),
            env: Default::default(),
            dir: None,
            after: vec![],
            ready: None,
            hooks: vec![],
            stop: None,
            stop_grace_ms: None,
            notify: false,
        };
        let planned = Planned {
            plan: Plan { processes: vec![p] },
            endpoint: Endpoint::default(),
            restart: None,
            supervised: false,
            ready_within: Duration::from_secs(10),
        };
        Box::pin(async move { Ok(planned) })
    }

    fn structure(&self) -> Option<&dyn Structure> {
        Some(self)
    }
}

impl Structure for Provisioning {
    fn objects<'a>(&'a self, _: &'a PlanCtx) -> BoxFuture<'a, Result<Vec<Object>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn converge<'a>(&'a self, ctx: &'a PlanCtx) -> BoxFuture<'a, Result<(), String>> {
        std::fs::write(ctx.data_dir.join("provisioning"), "").unwrap();
        Box::pin(std::future::pending())
    }

    fn prune<'a>(&'a self, _: &'a PlanCtx, _: &'a [Object]) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shutdown_lets_one_save_that_is_being_provisioned() {
    let d = Dir::new("starting-made");
    let e = Engine::builder("t", d.path())
        .service(Service::planned("app", Arc::new(Provisioning(saver(&d)))))
        .build()
        .unwrap();
    let wake = begun(&e, &d).await;
    let making = e.stack().cluster_dir("app").join("provisioning");
    assert!(eventually(Duration::from_secs(10), || making.exists()).await);
    e.shutdown().await;
    assert!(d.file("saved").exists(), "it was killed unasked");
    wake.await.unwrap();
}
