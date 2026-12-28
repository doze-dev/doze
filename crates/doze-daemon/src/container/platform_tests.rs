//! The platform that a block asks for, against the scripted engine: every pull asks for it, and an image or a container of
//! another one is not taken for it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::reset_tests::*;
use doze_containers_client::fake::FakeEngine;
use serde_json::{Value, json};

/// The image for arm64, and the one for amd64.
const ARM: char = 'b';
const AMD: char = 'c';
/// The one for this machine, and the one that is not.
const HERE: char = if cfg!(target_arch = "x86_64") {
    AMD
} else {
    ARM
};
const THERE: char = if cfg!(target_arch = "x86_64") {
    ARM
} else {
    AMD
};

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

fn refuses(why: &str) -> String {
    always("image.pull", &fault("registry", why))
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
        "\nfix: to run that one, write platform = \"linux/amd64\"",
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

/// Another block pulled the name for the other platform: this one asked for none, and gets the image for this machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_block_that_says_no_platform_gets_this_machines_image() {
    let s = Scratch::new("unasked");
    let fake = engine(&s, &[image(THERE, true)], None, HERE);
    planner(&s.0, DB).provide().unwrap();
    assert_eq!(pulled(&fake).len(), 1);
    fake.answer(&images(&[image(HERE, true)])).unwrap();
    planner(&s.0, DB).provide().unwrap();
    assert_eq!(pulled(&fake).len(), 1, "it is there now");
}

/// There is none for this machine, or none can be had: what is there is taken, as ever, and asked for once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_image_of_another_platform_is_taken_when_there_is_none_for_this_machine() {
    let no = doze_oci::Error::NoPlatform {
        wanted: "linux/here".into(),
        available: "linux/there".into(),
    };
    let rows = [
        ("the registry has one platform", brings(THERE)),
        ("it has others only", refuses(&no.to_string())),
        ("it is not reached", refuses("no route to host")),
    ];
    for (n, (case, pull)) in rows.into_iter().enumerate() {
        let s = Scratch::new(&format!("nothere{n}"));
        let fake = engine(&s, &[image(THERE, true)], None, THERE);
        fake.answer(&pull).unwrap();
        planner(&s.0, DB).make_ready().await.unwrap();
        assert_eq!(pulled(&fake).len(), 1, "{case}");
        assert_eq!(asked(&fake, "container.create").len(), 1, "{case}");
        assert!(asked(&fake, "container.remove").is_empty(), "{case}");
    }
}

/// Somebody built it here, or loaded it, for that platform: no pull puts another in its place.
#[test]
fn an_image_that_was_not_pulled_is_taken_as_it_is() {
    let s = Scratch::new("built");
    let mut built = image(THERE, true);
    built["origin"] = "built".into();
    let fake = engine(&s, &[built], None, HERE);
    planner(&s.0, DB).provide().unwrap();
    assert!(pulled(&fake).is_empty());
}

/// The name is moved to the other platform's image between the look and the container.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_container_made_from_another_blocks_image_is_taken_back() {
    let s = Scratch::new("moved");
    let there = [image(HERE, true), image(THERE, false)];
    let fake = engine(&s, &there, None, THERE);
    let why = planner(&s.0, DB).make_ready().await.unwrap_err();
    assert!(why.contains("start again"), "{why}");
    assert_eq!(asked(&fake, "container.remove").len(), 1);
}

/// One that is there already, of a doze that took what was there, is left as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_container_that_asked_for_no_platform_is_not_made_again() {
    let s = Scratch::new("leftalone");
    let p = planner(&s.0, DB);
    let mut labels = ours();
    labels[super::request::SPEC_LABEL] = p.want.fingerprint().into();
    let fake = engine(
        &s,
        &[image(THERE, true)],
        Some(made_from(THERE, &labels)),
        HERE,
    );
    p.make_ready().await.unwrap();
    assert!(pulled(&fake).is_empty());
    assert!(asked(&fake, "container.create").is_empty());
}

/// What it was made from is not known, and it would pass for a good one at the next start.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_container_whose_image_cannot_be_looked_at_is_taken_back() {
    let s = Scratch::new("unlooked");
    let fake = engine(&s, &[], None, HERE);
    fake.answer(&always(
        "image.list",
        &fault("internal", "the disk went away"),
    ))
    .unwrap();
    let there = json!({"ok": {"images": [image(HERE, true)]}});
    for _ in 0..2 {
        fake.answer(&on("image.list", &there)).unwrap();
    }
    let why = planner(&s.0, DB).make_ready().await.unwrap_err();
    assert!(why.contains("the disk went away"), "{why}");
    assert_eq!(asked(&fake, "container.create").len(), 1);
    assert_eq!(asked(&fake, "container.remove").len(), 1);
}

/// The engine makes no container for a platform from an image that names its system and no architecture. So that is said
/// while the older container is still there. A block that says no platform runs on it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_image_that_names_no_architecture_is_refused_before_anything_is_removed() {
    let mut half = image(ARM, true);
    half["platform"] = json!({"os": "linux", "architecture": ""});
    let s = Scratch::new("half");
    let older = made_from(ARM, &ours());
    let fake = engine(&s, std::slice::from_ref(&half), Some(older), ARM);
    fake.answer(&brings_this(half.clone())).unwrap();
    let why = planner(&s.0, &db("arm64")).make_ready().await.unwrap_err();
    assert!(why.contains("no image for linux/arm64"), "{why}");
    assert!(asked(&fake, "container.create").is_empty());
    assert!(asked(&fake, "container.remove").is_empty());
    drop(fake);
    let s = Scratch::new("halfany");
    let fake = engine(&s, &[half], None, ARM);
    planner(&s.0, DB).make_ready().await.unwrap();
    assert!(pulled(&fake).is_empty());
    assert_eq!(asked(&fake, "container.create").len(), 1);
}
