//! What of a stack's containers is taken for left running, and how it ends, against the scripted engine.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::{LeftContainer, NotStopped, look, stop};
use crate::container::reset_tests::{OURS, Scratch, always, fault, made, ours, start_in, volumes};
use doze_config::Config;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const HCL: &str = r#"stack = "shop"
container "db" {
  image = "postgres:17"
}
container "common" {
  image  = "valkey:9"
  shared = true
}
"#;

struct Case {
    dir: Scratch,
    cfg: Config,
    fake: FakeEngine,
}

/// The stack, with an engine that answers `stop` and has db's container in `phase`, with `labels`.
fn case(tag: &str, (phase, labels): (&str, &Value), stop: &Value) -> Case {
    let dir = Scratch::new(tag);
    let project = dir.0.join("shop");
    std::fs::create_dir_all(&project).unwrap();
    let home = dir.0.join("home");
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), home.to_string_lossy().into_owned())]);
    let path = project.join("doze.hcl").to_string_lossy().into_owned();
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(HCL, &path, o, false)
    })
    .unwrap();
    let mut its = made(OURS, "shop-db", labels);
    its["ok"]["container"]["phase"] = json!(phase);
    let run = crate::container::engine_socket(&home);
    let run = run.parent().unwrap();
    let lines = [
        always("container.inspect", &its),
        always("volume.list", &volumes(&[])),
        always("container.stop", stop),
    ];
    let fake = start_in(run, &lines);
    Case { dir, cfg, fake }
}

/// The engine's phase of the container, and whose it is → what is left, and that `stop` stops that and no more.
#[test]
fn a_container_that_is_up_is_left_running_and_ends_in_its_own_time() {
    let its = |asleep| {
        Some(LeftContainer {
            block: "db".into(),
            container: "shop-db".into(),
            asleep,
        })
    };
    let others = json!({"dev.doze.stack": "market", "dev.doze.block": "db"});
    for (n, (phase, labels, want)) in [
        ("running", ours(), its(false)),
        ("waking", ours(), its(false)),
        ("asleep", ours(), its(true)),
        ("exited", ours(), None),
        ("created", ours(), None),
        ("running", others, None),
        // One that somebody made by hand with that name.
        ("running", json!({}), None),
    ]
    .into_iter()
    .enumerate()
    {
        let c = case(
            &format!("lr{n}"),
            (phase, &labels),
            &crate::container::reset_tests::done(),
        );
        let data = c.dir.0.join("data");
        std::fs::create_dir_all(data.join("run")).unwrap();
        let left = look(&data, Some(&c.cfg));
        assert_eq!(left.containers.first(), want.as_ref(), "{phase} {labels}");
        assert!(
            left.containers.len() <= 1,
            "the shared one is not this stack's"
        );
        assert!(
            !c.fake.ops().contains(&"container.stop".to_owned()),
            "a look stops nothing"
        );

        let done = stop(&data, Some(&c.cfg), &mut |_| {}).unwrap();
        let stops = c
            .fake
            .seen()
            .into_iter()
            .filter(|l| l.contains("container.stop"));
        let stops: Vec<String> = stops.collect();
        assert_eq!(stops.len(), usize::from(want.is_some()), "{phase} {labels}");
        // Its own time to stop, which the engine knows: a limit named here would cut a database short.
        assert!(
            stops
                .iter()
                .all(|s| s.contains("shop-db") && !s.contains("grace_secs"))
        );
        assert_eq!(done.len(), stops.len());
        assert!(
            !c.fake
                .ops()
                .iter()
                .any(|o| o.contains("remove") || o.contains("kill"))
        );
    }
}

#[test]
fn one_that_does_not_stop_is_said_and_an_engine_that_does_not_run_is_not_asked() {
    let refuses = fault("internal", "the VM is busy");
    let c = case("lr-no", ("running", &ours()), &refuses);
    let data = c.dir.0.join("data");
    std::fs::create_dir_all(data.join("run")).unwrap();
    let Err(NotStopped::Containers(why)) = stop(&data, Some(&c.cfg), &mut |_| {}) else {
        panic!("it was said to have stopped");
    };
    assert!(
        why.contains("shop-db") && why.contains("the VM is busy"),
        "{why}"
    );
    drop(c.fake);
    assert_eq!(look(&data, Some(&c.cfg)).containers, []);
}
