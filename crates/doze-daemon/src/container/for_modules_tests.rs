//! The built-in engine for a module, against the scripted engine: found with `engine.status` alone (nothing woken),
//! not found when uninstalled or silent, and only the containers carrying the owner's label stopped or removed.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::BuiltIn;
use super::imp::{Do, each_owned, locate};
use doze_containers_client::fake::FakeEngine;
use doze_engine::modules::ContainerHost;
use doze_module_proto::msg::instance::Address;
use std::path::PathBuf;

const HELLO: &str = r#"{"hello": {"proto": 1, "version": "0.1.3"}}"#;
const OWNER: &str = "aws/aws.shop";

struct Home(PathBuf);

impl Home {
    fn new(tag: &str) -> Home {
        let d = std::env::temp_dir().join(format!("dzm-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Home(d)
    }

    fn run(&self) -> PathBuf {
        doze_containers_client::dirs::Dirs::under(&self.0, &std::env::temp_dir()).run
    }

    fn engine(&self, lines: &[String]) -> FakeEngine {
        let mut all = vec![HELLO.to_owned()];
        all.extend_from_slice(lines);
        FakeEngine::start(&self.run(), &all.join("\n")).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn status() -> String {
    r#"{"on": "engine.status", "repeat": true, "frames": [{"ok": {"engine": {"vm": "asleep", "running": 0, "version": "0.1.3"}}}]}"#.into()
}

fn container(id: char, phase: &str, owner: Option<&str>) -> String {
    let labels = owner.map_or_else(String::new, |o| {
        format!(r#""labels": {{"dev.doze.owner": "{o}"}}"#)
    });
    let id = id.to_string().repeat(64);
    format!(
        r#"{{"id": "{id}", "name": "c-{}", "image": "lambda:latest", "image_digest": "sha256:{}", "phase": "{phase}", "created_ms": 1, "request": {{{labels}}}, "sleep": {{"rule": "never"}}}}"#,
        &id[..4],
        "b".repeat(64)
    )
}

/// Four containers: the owner's running and exited ones, another stack's instance of the same name, and one with no
/// label at all.
fn listed() -> String {
    let all = [
        container('a', "running", Some(OWNER)),
        container('b', "exited", Some(OWNER)),
        container('c', "running", Some("aws/aws.market")),
        container('d', "running", None),
    ]
    .join(", ");
    format!(
        r#"{{"on": "container.list", "repeat": true, "frames": [{{"ok": {{"containers": [{all}]}}}}]}}"#
    )
}

fn done(op: &str) -> String {
    format!(r#"{{"on": "{op}", "repeat": true, "frames": [{{"ok": {{"done": {{}}}}}}]}}"#)
}

/// The ids each `op` was asked about, in order.
fn asked(e: &FakeEngine, op: &str) -> Vec<String> {
    e.seen()
        .iter()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["op"] == op)
        .map(|v| v["container"].as_str().unwrap_or_default()[..1].to_owned())
        .collect()
}

#[test]
fn the_engine_is_found_by_its_status_and_handed_as_its_docker_socket() {
    let home = Home::new("found");
    let e = home.engine(&[status()]);
    let got = locate(&home.0).unwrap();
    let want = home.run().join("docker.sock");
    assert_eq!(got, Address::Unix(want.to_string_lossy().into_owned()));
    assert_eq!(e.ops(), ["engine.status"], "nothing is woken");
}

#[test]
fn no_engine_is_handed_when_it_is_uninstalled_or_silent() {
    let home = Home::new("none");
    let why = locate(&home.0).unwrap_err();
    assert!(why.contains("no containers engine answers"), "{why}");
    let e = home.engine(&[status()]);
    let record = doze_containers_client::uninstalled::record(&home.0);
    std::fs::create_dir_all(record.parent().unwrap()).unwrap();
    std::fs::write(&record, r#"{"uninstalled": {"at_ms": 0, "by": "dzc"}}"#).unwrap();
    let why = locate(&home.0).unwrap_err();
    assert!(why.contains("uninstalled"), "{why}");
    assert_eq!(each_owned(&home.0, OWNER, Do::Remove), Ok(0));
    assert!(
        e.ops().is_empty(),
        "nothing is asked of an uninstalled engine"
    );
}

#[test]
fn only_the_owners_containers_are_stopped_or_removed() {
    let home = Home::new("owned");
    let e = home.engine(&[listed(), done("container.stop"), done("container.remove")]);
    assert_eq!(each_owned(&home.0, OWNER, Do::Stop), Ok(1));
    assert_eq!(asked(&e, "container.stop"), ["a"], "the running one alone");
    assert_eq!(each_owned(&home.0, OWNER, Do::Remove), Ok(2));
    assert_eq!(asked(&e, "container.remove"), ["a", "b"]);
    let removes: Vec<serde_json::Value> = e
        .seen()
        .iter()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["op"] == "container.remove")
        .collect();
    assert!(
        removes
            .iter()
            .all(|v| v["force"] == true && v["volumes"] == true)
    );
    assert_eq!(
        each_owned(&home.0, "", Do::Remove),
        Ok(0),
        "no owner owns nothing"
    );
}

#[test]
fn with_no_engine_there_is_nothing_of_the_owners_to_touch() {
    let home = Home::new("silent");
    assert_eq!(each_owned(&home.0, OWNER, Do::Stop), Ok(0));
}

#[tokio::test(flavor = "current_thread")]
async fn the_engine_is_found_once_and_kept() {
    let home = Home::new("once");
    let host = BuiltIn::new(home.0.clone());
    assert_eq!(host.locate().await, None, "none yet");
    let e = home.engine(&[status()]);
    let first = host.locate().await;
    assert!(first.is_some());
    assert_eq!(host.locate().await, first);
    assert_eq!(e.ops(), ["engine.status"], "asked once");
}
