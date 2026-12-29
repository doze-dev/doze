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
struct Provisioning {
    main: Vec<String>,
    hooks: Vec<Vec<String>>,
    grace_ms: Option<u32>,
}

impl Planner for Provisioning {
    fn plan<'a>(&'a self, _: &'a PlanCtx) -> BoxFuture<'a, Result<Planned, String>> {
        let (program, args) = self.main.split_first().unwrap();
        let p = Process {
            name: "main".into(),
            program: program.clone(),
            args: args.to_vec(),
            env: Default::default(),
            dir: None,
            after: vec![],
            ready: None,
            hooks: self.hooks.clone(),
            stop: None,
            stop_grace_ms: self.grace_ms,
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
        .service(Service::planned(
            "app",
            Arc::new(Provisioning {
                main: saver(&d),
                hooks: vec![],
                grace_ms: None,
            }),
        ))
        .build()
        .unwrap();
    let wake = begun(&e, &d).await;
    let making = e.stack().cluster_dir("app").join("provisioning");
    assert!(eventually(Duration::from_secs(10), || making.exists()).await);
    e.shutdown().await;
    assert!(d.file("saved").exists(), "it was killed unasked");
    wake.await.unwrap();
}

/// A module's hook that fills its engine's data: it has the time that the engine declares, and the engine goes after it.
#[tokio::test(flavor = "multi_thread")]
async fn a_shutdown_lets_a_hook_finish() {
    let d = Dir::new("starting-hook");
    let at = d.path().display();
    let main = format!(
        "trap 'test -f {at}/saved && echo after > {at}/order; exit 0' TERM; while :; do sleep 0.05; done"
    );
    // Longer than a stop that declares nothing gives.
    let hook = saver(&d).join("\n").replace("sleep 1;", "sleep 10;");
    let hook: Vec<String> = hook.split('\n').map(str::to_owned).collect();
    let planner = Provisioning {
        main: sh(&main),
        hooks: vec![hook],
        grace_ms: Some(30_000),
    };
    let e = Engine::builder("t", d.path())
        .service(Service::planned("app", Arc::new(planner)))
        .build()
        .unwrap();
    let wake = begun(&e, &d).await;
    e.shutdown().await;
    assert!(d.file("saved").exists(), "it was killed");
    assert!(d.file("order").exists(), "the engine goes last");
    assert!(all_gone(&[pid_in(&d.file("up"))]).await);
    wake.await.unwrap();
}

/// A migration that a stop finds halfway: it finishes what it is at, the app that it works on is stopped after it, and
/// until then the instance is not asleep.
#[tokio::test(flavor = "multi_thread")]
async fn a_step_ends_before_the_instance_is_asleep() {
    for setup in [true, false] {
        let d = Dir::new(if setup { "step-setup" } else { "step-ready" });
        let at = d.path().display();
        let step = doze_engine::Step::argv(saver(&d));
        let main = format!(
            "trap 'test -f {at}/saved && echo after > {at}/order; exit 0' TERM; while :; do sleep 0.05; done"
        );
        let mut spec = ProcessSpec::new(sh(&main), d.path());
        match setup {
            true => spec.setup = vec![step],
            false => spec.on_ready = vec![step],
        }
        let e = Engine::builder("t", d.path())
            .service(svc("app", spec))
            .build()
            .unwrap();
        let wake = begun(&e, &d).await;
        let stopping = tokio::spawn({
            let e = e.clone();
            async move { e.stop("app", Cause::Command).await }
        });
        // The first moment that it is said to be asleep.
        let asleep = || e.get("app").unwrap().state == doze_engine::State::Reaped;
        assert!(eventually(Duration::from_secs(30), asleep).await);
        assert!(
            d.file("saved").exists(),
            "setup {setup}: it still saves, or was killed unasked"
        );
        stopping.await.unwrap().unwrap();
        assert_eq!(d.file("order").exists(), !setup, "the app goes last");
        assert_eq!(e.get("app").unwrap().state, doze_engine::State::Reaped);
        wake.await.unwrap();
        e.shutdown().await;
    }
}

/// `doze down --now` does not wait for one that takes its time.
#[tokio::test(flavor = "multi_thread")]
async fn a_hurry_cuts_a_step_short() {
    let d = Dir::new("step-hurry");
    let line = format!(
        "trap '' TERM; echo $$ > {}/up; while :; do sleep 0.05; done",
        d.path().display()
    );
    let mut spec = ProcessSpec::new(sh("sleep 60"), d.path());
    spec.on_ready = vec![doze_engine::Step::argv(sh(&line))];
    let e = Engine::builder("t", d.path())
        .service(svc("app", spec))
        .build()
        .unwrap();
    let wake = begun(&e, &d).await;
    let began = std::time::Instant::now();
    let down = tokio::spawn({
        let e = e.clone();
        async move { e.shutdown().await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    e.hurry();
    down.await.unwrap();
    assert!(
        began.elapsed() < Duration::from_secs(6),
        "{:?}",
        began.elapsed()
    );
    assert!(all_gone(&[pid_in(&d.file("up"))]).await);
    wake.await.unwrap();
}

fn sh(line: &str) -> Vec<String> {
    vec!["/bin/sh".into(), "-c".into(), line.into()]
}

/// A stop in the first moment of a step of a migration, while its program is only being started: none of them runs once the
/// app that they work on was asked to stop.
#[tokio::test(flavor = "multi_thread")]
async fn no_step_begins_on_what_is_being_stopped() {
    let d = Dir::new("step-between");
    let at = d.path().display();
    let main = format!(
        "echo $$ > {at}/up; trap 'echo asked > {at}/asked; sleep 0.3; exit 0' TERM; while :; do sleep 0.02; done"
    );
    let line = format!(
        "echo began >> {at}/steps; sleep 0.05; if test -f {at}/asked; then echo late > {at}/late; fi"
    );
    let mut spec = ProcessSpec::new(sh(&main), d.path());
    spec.on_ready = vec![doze_engine::Step::argv(sh(&line)); 20];
    let e = Engine::builder("t", d.path())
        .service(svc("app", spec))
        .build()
        .unwrap();
    for round in 0..6 {
        let wake = begun(&e, &d).await;
        let began = || std::fs::read_to_string(d.path().join("steps")).unwrap_or_default();
        while began().lines().count() <= round % 4 {
            tokio::time::sleep(Duration::from_micros(200)).await;
        }
        e.stop("app", Cause::Command).await.unwrap();
        wake.await.unwrap();
        assert!(!d.path().join("late").exists(), "round {round}");
        for file in ["asked", "up", "steps"] {
            let _ = std::fs::remove_file(d.path().join(file));
        }
    }
    e.shutdown().await;
}
