//! doctor looks at the containers engine when the project has a container, and only then: without it nothing of that
//! project's containers starts, and no other check would say so.
#![cfg(unix)]
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;

/// The engine's row of `doze doctor` for a project with this doze.hcl, with the engine there or not.
fn row(hcl: &str, engine: bool) -> Option<serde_json::Value> {
    let mut lines = vec!["project bare".to_owned()];
    lines.extend(engine.then(|| "engine awake".to_owned()));
    let (sb, host, _) = setup::prepare(&lines);
    std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
    let args = ["--json", "doctor"];
    let ran = fixture::run(&sb, &host, Terminals::default(), false, &args);
    let v: serde_json::Value = serde_json::from_str(&ran.stdout).unwrap();
    let checks = v["data"]["checks"].as_array().unwrap();
    let found = checks.iter().find(|c| c["name"] == "containers engine");
    found.cloned()
}

const OWN: &str = "container \"db\" {\n  image = \"postgres:18\"\n  port = 5432\n}\n";
const SHARED: &str =
    "container \"db\" {\n  image = \"postgres:18\"\n  port = 5432\n  shared = true\n}\n";
const NONE: &str = "app \"api\" {\n  run = \"true\"\n}\n";

#[test]
fn a_project_with_a_container_is_told_that_there_is_no_engine() {
    for hcl in [OWN, SHARED] {
        let row = row(hcl, false).expect("a row");
        assert_eq!(row["state"], "fail", "{row}");
        let said = row["detail"].as_str().unwrap();
        assert!(said.contains("doze containers install"), "{said}");
        assert!(!said.contains("engine start"), "{said}");
    }
}

#[test]
fn one_whose_engine_answers_is_told_so_and_one_without_containers_nothing() {
    assert_eq!(row(OWN, true).expect("a row")["state"], "ok");
    assert_eq!(row(NONE, false), None);
}

/// What `doze containers doctor` prints against a scripted engine, or none.
fn containers_doctor(engine: Option<&str>) -> String {
    let mut lines = vec!["project bare".to_owned()];
    lines.extend(engine.map(str::to_owned));
    let (sb, host, _) = setup::prepare(&lines);
    let args = ["containers", "doctor"];
    fixture::run(&sb, &host, Terminals::default(), false, &args).stdout
}

/// An engine that has something to say of itself was not tested, and nothing said so: the three real tests were left out.
#[test]
fn an_engine_with_a_problem_is_tested_and_tests_left_out_are_said() {
    let said = containers_doctor(Some("engine doctor-problem"));
    assert!(said.contains("the VM's clock is behind"), "{said}");
    assert!(said.contains("could not pull busybox"), "tested: {said}");
    let left_out = "the tests with a container were not made";
    assert!(said.contains(left_out), "and the rest said: {said}");
    let said = containers_doctor(None);
    assert!(said.contains(left_out), "{said}");
}
