//! The platform that a block asks for, against the scripted engine: every pull asks for it, and an image or a container of
//! another one is not taken for it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::reset_tests::*;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};

/// The image for arm64, and the one for amd64.
const ARM: char = 'b';
const AMD: char = 'c';

fn digest(of: char) -> String {
    format!("sha256:{}", of.to_string().repeat(64))
}

/// The image as the engine has it; `named`, when `postgres:17` is this one.
fn image(of: char, named: bool) -> Value {
    let architecture = if of == ARM { "arm64" } else { "amd64" };
    let references: &[&str] = if named { &["postgres:17"] } else { &[] };
    json!({"digest": digest(of), "references": references, "platform": {"os": "linux", "architecture": architecture},
        "unique_bytes": 1, "shared_bytes": 0, "pulled_ms": 1})
}

fn images(all: &[Value]) -> String {
    always("image.list", &json!({"ok": {"images": all}}))
}

/// Every pull brings the image `of`.
fn brings(of: char) -> String {
    brings_this(image(of, true))
}

fn brings_this(mut ready: Value) -> String {
    ready["step"] = "ready".into();
    ready["event"] = "pull".into();
    ready["seq"] = 1.into();
    ready["at_ms"] = 1.into();
    let frames = json!([{"ok": {"done": {}}}, {"event": ready}, {"end": {}}]);
    json!({"on": "image.pull", "repeat": true, "frames": frames}).to_string()
}

fn made_from(of: char, labels: &Value) -> Value {
    let mut made = made(OURS, "shop-db", labels);
    made["ok"]["container"]["image_digest"] = digest(of).into();
    made
}

/// db, for `platform`.
fn db(platform: &str) -> String {
    let line = format!("image = \"postgres:17\"\n  platform = \"linux/{platform}\"");
    DB.replace("image = \"postgres:17\"", &line)
}

/// An engine that has `there`, `has` for a container or none, and whose pulls and creates are of `of`.
fn engine(s: &Scratch, there: &[Value], has: Option<Value>, of: char) -> FakeEngine {
    let none = fault("not-found", "no such container: shop-db");
    start(
        &s.0,
        &[
            always("container.inspect", &has.unwrap_or(none)),
            images(there),
            brings(of),
            always("volume.list", &volumes(&[data(&[])])),
            always("container.stop", &done()),
            always("container.remove", &done()),
            always("container.create", &made_from(of, &ours())),
        ],
    )
}

fn pulled(fake: &FakeEngine) -> Vec<String> {
    let all = asked(fake, "image.pull");
    let of = |v: &Value| {
        v["platform"]["architecture"]
            .as_str()
            .unwrap_or("any")
            .to_owned()
    };
    all.iter().map(of).collect()
}

/// A start and a wake (`make_ready`), and the image of a shared container that changes (`provide`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pull_is_for_the_platform_of_its_block() {
    let s = Scratch::new("platform");
    let fake = engine(&s, &[], None, AMD);
    let p = planner(&s.0, &db("amd64"));
    p.provide().unwrap();
    assert_eq!(pulled(&fake), ["amd64"]);
    p.make_ready().await.unwrap();
    let all = pulled(&fake);
    assert!(all.len() > 1 && all.iter().all(|a| a == "amd64"), "{all:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_image_that_is_there_for_another_platform_is_pulled() {
    let s = Scratch::new("otherplatform");
    let fake = engine(&s, &[image(ARM, true)], None, AMD);
    planner(&s.0, &db("amd64")).provide().unwrap();
    assert_eq!(pulled(&fake), ["amd64"]);
    // Who asks for none takes what is there, as before, and so does who asks for that one.
    planner(&s.0, DB).provide().unwrap();
    planner(&s.0, &db("arm64")).provide().unwrap();
    assert_eq!(pulled(&fake).len(), 1);
}

/// Of an older doze, which made it from whatever was there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_container_of_another_platform_is_made_again() {
    let s = Scratch::new("remade");
    let p = planner(&s.0, &db("amd64"));
    let mut labels = ours();
    labels[super::request::SPEC_LABEL] = p.want.fingerprint().into();
    let there = [image(ARM, true), image(AMD, false)];
    let fake = engine(&s, &there, Some(made_from(ARM, &labels)), AMD);
    p.make_ready().await.unwrap();
    assert!(pulled(&fake).iter().all(|a| a == "amd64"));
    assert_eq!(asked(&fake, "container.remove").len(), 1);
    assert_eq!(asked(&fake, "container.create").len(), 1);
}

/// The registry has it for another platform only: the error says which, and the line to write.
#[test]
fn an_image_that_is_not_for_the_platform_says_what_to_write() {
    let s = Scratch::new("noplatform");
    let no = doze_oci::Error::NoPlatform {
        wanted: "linux/arm64".into(),
        available: "linux/amd64, unknown/unknown".into(),
    };
    let _fake = start(
        &s.0,
        &[
            images(&[]),
            always("image.pull", &fault("registry", &no.to_string())),
        ],
    );
    let why = planner(&s.0, DB).provide().unwrap_err();
    for part in [
        "no image for linux/arm64",
        "linux/amd64",
        "platform = \"linux/amd64\"",
    ] {
        assert!(why.contains(part), "{part:?} in {why}");
    }
}

/// An image of one platform alone comes whatever is asked for.
#[test]
fn an_image_that_comes_for_another_platform_is_refused() {
    let s = Scratch::new("oneplatform");
    let _fake = engine(&s, &[], None, AMD);
    let why = planner(&s.0, &db("arm64")).provide().unwrap_err();
    for part in ["linux/arm64", "platform = \"linux/amd64\""] {
        assert!(why.contains(part), "{part:?} in {why}");
    }
}

/// Its config names neither an operating system nor an architecture (one made by hand, or by an old builder): the engine
/// runs it for any platform.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_image_that_says_no_platform_is_one_for_each() {
    let mut mute = image(ARM, true);
    mute["platform"] = json!({"os": "", "architecture": ""});
    let s = Scratch::new("mute");
    let fake = engine(&s, std::slice::from_ref(&mute), None, ARM);
    planner(&s.0, &db("arm64")).make_ready().await.unwrap();
    assert!(pulled(&fake).is_empty());
    assert_eq!(asked(&fake, "container.create").len(), 1);
    drop(fake);
    // The same, not there yet.
    let s = Scratch::new("mutepull");
    let fake = engine(&s, &[], None, ARM);
    fake.answer(&brings_this(mute)).unwrap();
    planner(&s.0, &db("arm64")).provide().unwrap();
    assert_eq!(pulled(&fake).len(), 1);
}
