//! What of a stack's containers is taken for left running, and how it ends, against the scripted engine.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::{Done, LeftContainer, NotStopped, look, stop};
use crate::container::reset_tests::{
    OURS, Scratch, always, asked, done, fault, made, ours, start_in, volumes,
};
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

/// web needs api, which needs db; alone is by itself.
const FOUR: &str = r#"stack = "shop"
container "db" {
  image = "postgres:17"
}
container "api" {
  image = "api:1"
  after = [container.db]
}
container "web" {
  image = "web:1"
  after = [container.api]
}
container "alone" {
  image = "alone:1"
}
"#;

struct Case {
    dir: Scratch,
    cfg: Config,
    fake: FakeEngine,
}

/// The stack, with an engine that answers `stop` and has db's container in `phase`, with `labels`.
fn case(tag: &str, (phase, labels): (&str, &Value), stop: &Value) -> Case {
    let mut its = made(OURS, "shop-db", labels);
    its["ok"]["container"]["phase"] = json!(phase);
    let lines = [
        always("container.inspect", &its),
        always("volume.list", &volumes(&[])),
        always("container.stop", stop),
    ];
    with(tag, HCL, &lines)
}

/// The stack of `hcl`, with an engine that answers by `lines`.
fn with(tag: &str, hcl: &str, lines: &[String]) -> Case {
    let dir = Scratch::new(tag);
    let project = dir.0.join("shop");
    std::fs::create_dir_all(&project).unwrap();
    let home = dir.0.join("home");
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), home.to_string_lossy().into_owned())]);
    let path = project.join("doze.hcl").to_string_lossy().into_owned();
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(hcl, &path, o, false)
    })
    .unwrap();
    let run = crate::container::engine_socket(&home);
    let fake = start_in(run.parent().unwrap(), lines);
    std::fs::create_dir_all(dir.0.join("data/run")).unwrap();
    Case { dir, cfg, fake }
}

/// The engine's line for the container of `block`, which runs.
fn runs(block: &str) -> String {
    let name = format!("shop-{block}");
    let labels = json!({"dev.doze.stack": "shop", "dev.doze.block": block});
    let mut its = made(OURS, &name, &labels);
    its["ok"]["container"]["phase"] = json!("running");
    json!({"on": "container.inspect", "when": {"container": name}, "repeat": true, "frames": [its]})
        .to_string()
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
        let c = case(&format!("lr{n}"), (phase, &labels), &done());
        let data = c.dir.0.join("data");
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

        let did = stop(&data, Some(&c.cfg), &mut |_| {}).unwrap();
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
        assert_eq!((did.said.len(), did.ended), (stops.len(), want.is_some()));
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
    let Err(NotStopped::Containers { why, .. }) = stop(&data, Some(&c.cfg), &mut |_| {}) else {
        panic!("it was said to have stopped");
    };
    assert!(
        why.contains("shop-db") && why.contains("the VM is busy"),
        "{why}"
    );
    drop(c.fake);
    let left = look(&data, Some(&c.cfg));
    assert_eq!((left.containers, left.unknown), (Vec::new(), None));
}

/// As a daemon's own end: an app writes its last to a database that is still there.
#[test]
fn each_ends_after_what_needs_it() {
    let mut lines: Vec<String> = ["db", "api", "web", "alone"].map(runs).to_vec();
    lines.push(always("container.stop", &done()));
    let c = with("lr-order", FOUR, &lines);
    stop(&c.dir.0.join("data"), Some(&c.cfg), &mut |_| {}).unwrap();
    let stops = asked(&c.fake, "container.stop");
    let mut stops: Vec<&str> = stops
        .iter()
        .map(|v| v["container"].as_str().unwrap())
        .collect();
    stops[..2].sort_unstable();
    assert_eq!(stops, ["shop-alone", "shop-web", "shop-api", "shop-db"]);
}

/// One that fails keeps none of the others from ending, and what did is said.
#[test]
fn one_that_fails_is_said_with_those_that_ended() {
    let mut lines: Vec<String> = ["db", "api", "web", "alone"].map(runs).to_vec();
    let no = fault("internal", "the VM is busy");
    lines.push(
        json!({"on": "container.stop", "when": {"container": "shop-api"}, "frames": [no]})
            .to_string(),
    );
    lines.push(always("container.stop", &done()));
    let c = with("lr-one", FOUR, &lines);
    let Err(NotStopped::Containers { why, done }) =
        stop(&c.dir.0.join("data"), Some(&c.cfg), &mut |_| {})
    else {
        panic!("all were said to have stopped");
    };
    assert!(
        why.contains("shop-api") && !why.contains("shop-db"),
        "{why}"
    );
    assert!(
        done.ended && done.said[0].contains("shop-alone, shop-web, shop-db"),
        "{done:?}"
    );
}

/// An engine that runs and fails, or says nothing: nobody knows what is up, and that is said once, soon, whatever the
/// number of containers.
#[test]
fn an_engine_that_does_not_say_is_said_and_asked_no_more() {
    let broken = always("container.inspect", &fault("internal", "the disk is full"));
    let silent = json!({"on": "container.inspect", "repeat": true, "frames": []}).to_string();
    for (tag, line, says) in [
        ("lr-err", broken, "the disk is full"),
        ("lr-slow", silent, ""),
    ] {
        let c = with(tag, FOUR, &[line, always("container.stop", &done())]);
        let data = c.dir.0.join("data");
        let since = std::time::Instant::now();
        let left = look(&data, Some(&c.cfg));
        assert!(since.elapsed() < 2 * super::LOOKS_WITHIN, "{tag}");
        assert!(left.containers.is_empty());
        assert!(left.unknown.unwrap().contains(says), "{tag}");
        assert_eq!(asked(&c.fake, "container.inspect").len(), 1, "{tag}");
        let Err(NotStopped::Containers { why, done }) = stop(&data, Some(&c.cfg), &mut |_| {})
        else {
            panic!("{tag}: it was said to have stopped");
        };
        assert!(
            why.contains("does not say which containers are up"),
            "{why}"
        );
        assert_eq!(done, Done::default());
        assert!(asked(&c.fake, "container.stop").is_empty());
    }
}

/// Another folder has the same stack name and block, and nothing says which of the two made it.
#[test]
fn one_that_may_be_another_projects_is_said_and_left() {
    let c = case("lr-whose", ("running", &ours()), &done());
    let hcl = c.dir.0.join("other/doze.hcl");
    std::fs::create_dir_all(hcl.parent().unwrap()).unwrap();
    std::fs::write(&hcl, HCL).unwrap();
    doze_projects::update(&c.dir.0.join("home/projects/other"), |r| {
        r.config = hcl.to_string_lossy().into_owned();
        r.name = "shop".into();
    })
    .unwrap();
    let data = c.dir.0.join("data");
    let left = look(&data, Some(&c.cfg));
    assert!(left.containers.is_empty());
    let (block, why) = &left.unsure[0];
    assert!(
        block == "db" && why.contains("shop-db") && why.contains("/other"),
        "{why}"
    );
    let did = stop(&data, Some(&c.cfg), &mut |_| {}).unwrap();
    assert!(
        !did.ended && did.said[0].starts_with("not stopped: "),
        "{did:?}"
    );
    assert!(asked(&c.fake, "container.stop").is_empty());
}

/// While somebody stops it, what is left is said to be stopping, not stopped.
#[test]
fn what_a_down_waits_for_is_said_to_stop() {
    let c = case("lr-while", ("running", &ours()), &done());
    let data = c.dir.0.join("data");
    assert_eq!(look(&data, Some(&c.cfg)).stopping, None);
    let held = crate::hold_to_stop(&data).unwrap();
    assert_eq!(look(&data, Some(&c.cfg)).stopping, Some(vec!["db".into()]));
    drop(held);
    // An uninstall has it: nothing is said of what runs.
    let held = crate::hold(&data).unwrap();
    assert_eq!(look(&data, Some(&c.cfg)), super::Left::default());
    drop(held);
}
