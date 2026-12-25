//! The plan of a reset with doze stopped, made from doze.hcl, the engine and the record of what ran: it says what a
//! daemon's plan and reset say.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::ContainerPlanner;
use super::reset_tests::*;
use crate::{Daemon, StackInfo, admin};
use doze_containers_client::fake::FakeEngine;
use doze_engine::Engine;
use doze_engine::applied::TaskRecord;
use std::collections::BTreeMap;
use std::path::Path;

/// With no daemon to ask, the plan is made from doze.hcl, the engine and the record of what ran: the same as the
/// daemon's, and a refusal when no engine answers.
#[test]
fn the_plan_made_with_doze_stopped_says_the_same() {
    let s = Scratch::new("off");
    let home = s.0.join("home");
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), home.to_string_lossy().into_owned())]);
    let src = format!("{DB}{TASKS}");
    let path = s.0.join("doze.hcl").to_string_lossy().into_owned();
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(&src, &path, o, false)
    })
    .unwrap();
    let mut a = doze_engine::applied::Applied::default();
    for t in ["migrate", "lint", "seed", "views"] {
        a.tasks.insert(t.into(), TaskRecord::default());
    }
    a.save(Path::new(&cfg.state_file())).unwrap();
    let i = cfg.instance("db").unwrap();
    let socket = ContainerPlanner::new(&cfg, i, "doze".into())
        .unwrap()
        .socket;
    let refused = || crate::reset_plan::declared(&cfg, "db").unwrap().refused;
    assert!(
        refused().contains("no containers engine answers"),
        "{}",
        refused()
    );
    let good = std::fs::read(cfg.state_file()).unwrap();
    std::fs::write(cfg.state_file(), "{").unwrap();
    assert!(refused().contains("mend it"), "{}", refused());
    std::fs::write(cfg.state_file(), good).unwrap();
    let lines = [
        HELLO.to_owned(),
        always("container.inspect", &made(OURS, "shop-db", &ours())),
        always("volume.list", &volumes(&[data(&[OURS])])),
    ];
    let _fake = FakeEngine::start(socket.parent().unwrap(), &lines.join("\n")).unwrap();
    let v = crate::reset_plan::declared(&cfg, "db").unwrap();
    assert_eq!(
        v.words().deletes_said(None),
        "container shop-db, volume shop-db-data"
    );
    // A task turned off is one that ran against the data all the same.
    assert_eq!(v.again, ["migrate", "seed", "views"]);
}

/// The tasks of doze.hcl: `seed` is disabled, and `views` needs it.
const TASKS: &str = r#"
task "migrate" {
  run   = "true"
  after = [container.db]
}
task "lint" {
  run = "true"
}
task "seed" {
  run     = "true"
  enabled = false
  after   = [task.migrate]
}
task "views" {
  run   = "true"
  after = [task.seed]
}
"#;

/// The engine made from the same doze.hcl, disabled tasks and all, says what the plan with doze stopped says, and marks
/// each: a disabled task's record outlives it, so it runs on the empty database once it is enabled again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_daemon_and_a_plan_without_one_run_the_same_tasks_again() {
    let s = Scratch::new("same");
    let path = s.0.join("doze.hcl").to_string_lossy().into_owned();
    let home = s.0.join("home").to_string_lossy().into_owned();
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), home)]);
    let read = |tasks: &str| {
        crate::entry::with_options("0.0.0", &doze_config::NoModules, env.clone(), |o| {
            doze_config::parse(&format!("{DB}{tasks}"), &path, o, false)
        })
        .unwrap()
    };
    let cfg = read(TASKS);
    let p = planner(&s.0, DB);
    let engine = |cfg: &doze_config::Config| {
        let wiring = doze_config::stack::Wiring {
            planner: &|_| p.clone(),
            extra_env: BTreeMap::new(),
            fetch: None,
            outside: &|_| None,
        };
        Engine::new(doze_config::stack::to_stack(cfg, &wiring)).unwrap()
    };
    let e = engine(&cfg);
    for t in ["migrate", "lint", "seed", "views"] {
        ran(&e, t);
    }
    let sock = s.0.join("admin.sock");
    let d = Daemon::at(e.clone(), BTreeMap::new(), StackInfo::default(), sock)
        .with_containers(crate::container::Containers::new(vec![p.clone()]));
    let socket = ContainerPlanner::new(&cfg, cfg.instance("db").unwrap(), "doze".into())
        .unwrap()
        .socket;
    let lines = [
        HELLO.to_owned(),
        always("container.inspect", &made(OURS, "shop-db", &ours())),
        always("volume.list", &volumes(&[data(&[OURS])])),
    ];
    let offline = {
        let _fake = FakeEngine::start(socket.parent().unwrap(), &lines.join("\n")).unwrap();
        crate::reset_plan::declared(&cfg, "db").unwrap()
    };
    let _fake = willing(&s.0, true, &[data(&[OURS])], &[]);
    let r = admin::reset(&d, "db", listed()).await;
    let did = r.reset.unwrap();
    assert_eq!(did.again, ["migrate", "seed", "views"]);
    assert_eq!(did.again, offline.again);
    let stale = |t: &str| e.task_record(t).unwrap().stale;
    assert_eq!(
        ["migrate", "seed", "views"].map(stale),
        ["db's data is new"; 3]
    );
    assert_eq!(stale("lint"), "");

    // Enabled again, in the daemon of another day: it runs when something needs it.
    let e = engine(&read(&TASKS.replace("enabled = false", "enabled = true")));
    let (needed, last) = (doze_engine::tasks::Ask::Needed, e.task_record("seed"));
    let why = doze_engine::tasks::why_run(needed, false, false, "", last.as_ref(), None);
    assert_eq!(why.as_deref(), Some("db's data is new"));
}
