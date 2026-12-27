//! A container made again keeps the unnamed volumes of the one before it, against the scripted engine: an image's
//! `VOLUME` that the block names no volume for holds all the data there is.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::engine::{Prepared, data_of, ensure};
use super::first_start::FirstStart;
use super::kept::{FILE, known, named, names, taken};
use super::request::{KEPT_LABEL, Want};
use super::reset::{Has, never_ran};
use super::reset_tests::HERE;
use doze_containers_client::fake::FakeEngine;
use doze_containers_proto::control::ContainerView;
use doze_runspec::Mount;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const DATA: &str = "/var/lib/postgresql";

pub(super) fn id(first: &str) -> String {
    format!("{first:0<64}")
}

/// The unnamed volume of the old container, and of the image's.
pub(super) fn data() -> String {
    id("da7a")
}

pub(super) fn unnamed(name: &str, by: &str) -> Value {
    json!({"name": name, "bytes": 9, "used_by": [by], "anonymous": true})
}

pub(super) fn mount(name: &str, target: &str) -> Mount {
    Mount::Volume {
        name: Some(name.to_owned()),
        target: target.to_owned(),
        read_only: false,
        nocopy: false,
        subpath: None,
    }
}

/// The container `id` as the engine shows it, made of `request`.
pub(super) fn container(id: &str, mut request: Value) -> Value {
    for (label, of) in [("stack", "shop"), ("block", "db")] {
        request["labels"][format!("dev.doze.{label}")] = of.into();
    }
    json!({"id": id, "name": "shop-db", "image": "db:1", "image_digest": format!("sha256:{}", self::id("bb")),
        "phase": "created", "created_ms": 1, "request": request, "sleep": {"rule": "never"}})
}

fn on(op: &str, ok: Value) -> Value {
    json!({"on": op, "frames": [{"ok": ok}]})
}

fn volumes(all: &[Value]) -> Value {
    let mut line = on("volume.list", json!({"volumes": all}));
    line["repeat"] = true.into();
    line
}

pub(super) struct Stack(PathBuf);

impl Drop for Stack {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Stack {
    pub(super) fn new(tag: &str) -> Stack {
        // Its own whatever the tag: tests run at once, and two that share a folder write over each other's notes.
        static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("dzkp-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // There from the start: the state folder's name is made of its path, as it is on the disk.
        std::fs::create_dir_all(&dir).unwrap();
        Stack(dir)
    }

    pub(super) fn cfg(&self, body: &str) -> doze_config::Config {
        let src = format!("stack = \"shop\"\ncontainer \"db\" {{\n  image = \"db:1\"\n{body}}}\n");
        let path = self.0.join("doze.hcl").to_string_lossy().into_owned();
        let home = self.0.join("h").to_string_lossy().into_owned();
        let env = BTreeMap::from([("DOZE_HOME".to_owned(), home)]);
        crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
            doze_config::parse(&src, &path, o, true)
        })
        .unwrap()
    }

    pub(super) fn want(&self, body: &str) -> (Want, FirstStart) {
        let cfg = self.cfg(body);
        let i = cfg.instance("db").unwrap();
        let want = Want::new(&cfg, i, i.container().unwrap());
        (want, FirstStart::of(&cfg, "db"))
    }

    pub(super) fn engine(&self, script: &[Value]) -> FakeEngine {
        let hello = json!({"hello": {"proto": 1, "version": "0.1.0"}});
        let mut image = on(
            "image.list",
            json!({"images": [{"digest": format!("sha256:{}", id("bb")),
            "references": ["docker.io/library/db:1"], "platform": {"os": "linux", "architecture": HERE},
            "unique_bytes": 1, "shared_bytes": 0, "pulled_ms": 1}]}),
        );
        image["repeat"] = true.into();
        let lines: Vec<String> = [&hello, &image]
            .into_iter()
            .chain(script)
            .map(Value::to_string)
            .collect();
        FakeEngine::start(&self.0.join("r"), &lines.join("\n")).unwrap()
    }
}

fn made(fake: &FakeEngine, want: &(Want, FirstStart)) -> Result<Prepared, String> {
    ensure(
        fake.socket(),
        &want.0,
        &want.1,
        &Default::default(),
        &Default::default(),
    )
}

/// What the new container is asked for.
fn asked(fake: &FakeEngine) -> Value {
    let seen = fake.seen();
    let line = seen
        .iter()
        .find(|l| l.contains("container.create"))
        .unwrap();
    let v: Value = serde_json::from_str(line).unwrap();
    v["request"].clone()
}

fn targets(request: &Value) -> Vec<(String, String)> {
    let mounts: Vec<Mount> = serde_json::from_value(request["mounts"].clone()).unwrap();
    let name = |m: &Mount| {
        named(std::slice::from_ref(m))
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    mounts
        .iter()
        .map(|m| (name(m), m.target().to_owned()))
        .collect()
}

fn gone() -> [Value; 2] {
    ["container.stop", "container.remove"].map(|op| on(op, json!({"done": {}})))
}

#[test]
fn a_changed_setting_keeps_the_unnamed_volume_and_the_same_data() {
    let s = Stack::new("set");
    let (old, new) = (id("01d0"), id("5ea7"));
    let request = json!({"mounts": [mount(&data(), DATA)]});
    let [stop, remove] = gone();
    let script = [
        on(
            "container.inspect",
            json!({"container": container(&old, request)}),
        ),
        volumes(&[unnamed(&data(), &old), unnamed(&data(), &new)]),
        stop,
        remove,
        on(
            "container.create",
            json!({"container": container(&new, json!({}))}),
        ),
        on(
            "container.inspect",
            json!({"container": container(&old, json!({}))}),
        ),
        on(
            "container.inspect",
            json!({"container": container(&new, json!({}))}),
        ),
    ];
    let fake = s.engine(&script);
    let want = s.want("  env = { TZ = \"UTC\" }\n");
    assert_eq!(made(&fake, &want).unwrap().id, new);
    let request = asked(&fake);
    assert_eq!(targets(&request), [(data(), DATA.to_owned())]);
    assert_eq!(request["labels"][KEPT_LABEL], data());
    assert!(
        names(want.1.folder(), "shop-db").unwrap().is_empty(),
        "the container says it itself now"
    );
    let data = |n: &str| data_of(fake.socket(), n, None).unwrap().1;
    assert_eq!(
        data("before"),
        data("after"),
        "projects have nothing to do again"
    );
}

/// Somebody deletes it in the moment between the two containers: the engine makes one of that name, which is not it.
#[test]
fn one_that_was_deleted_meanwhile_is_not_started_on_unsaid() {
    let s = Stack::new("lost");
    let (old, new) = (id("01d0"), id("5ea7"));
    let request = json!({"mounts": [mount(&data(), DATA)]});
    let [stop, remove] = gone();
    let there = on("volume.list", json!({"volumes": [unnamed(&data(), &old)]}));
    let mut other = unnamed(&data(), &new);
    other["anonymous"] = false.into();
    let fake = s.engine(&[
        on(
            "container.inspect",
            json!({"container": container(&old, request)}),
        ),
        there,
        stop,
        remove,
        on(
            "container.create",
            json!({"container": container(&new, json!({}))}),
        ),
        on("volume.list", json!({"volumes": [other]})),
        on("container.remove", json!({"done": {}})),
    ]);
    let why = made(&fake, &s.want("")).unwrap_err();
    assert!(
        why.contains(&data()) && why.contains("Nothing was started"),
        "{why}"
    );
    let ops = fake.ops();
    assert_eq!(ops.last().unwrap(), "container.remove");
    assert!(!ops.iter().any(|o| o == "volume.remove"));
}

/// The daemon dies, or the engine refuses, once the old one is gone: the next try still has its data.
#[test]
fn what_was_written_down_is_taken_over_by_the_next_try() {
    let s = Stack::new("next");
    let (old, new) = (id("01d0"), id("5ea7"));
    let want = s.want("");
    let request = json!({"mounts": [mount(&data(), DATA)]});
    let [stop, remove] = gone();
    let no = json!({"on": "container.create", "frames": [{"err": {"code": "internal", "message": "no"}}]});
    let there = on(
        "container.inspect",
        json!({"container": container(&old, request)}),
    );
    let fake = s.engine(&[there, volumes(&[unnamed(&data(), &old)]), stop, remove, no]);
    made(&fake, &want).unwrap_err();
    drop(fake);
    assert_eq!(names(want.1.folder(), "shop-db").unwrap(), [data()]);
    let not = json!({"on": "container.inspect", "frames": [{"err": {"code": "not-found", "message": "no"}}]});
    let fake = s.engine(&[
        not,
        volumes(&[unnamed(&data(), &new)]),
        on(
            "container.create",
            json!({"container": container(&new, json!({}))}),
        ),
    ]);
    made(&fake, &want).unwrap();
    assert_eq!(targets(&asked(&fake)), [(data(), DATA.to_owned())]);
    assert!(!want.1.folder().join(FILE).exists());
}

/// A volume the block names now takes the place; one with a name was never the image's.
#[test]
fn only_an_unnamed_volume_with_its_place_free_is_taken_over() {
    let s = Stack::new("which");
    let old = id("01d0");
    let (want, _) = s.want("  volume \"data\" { path = \"/data/\" }\n");
    let mounts = json!({"mounts": [mount(&id("a"), "/data"), mount(&id("b"), "/logs"), mount("cache", "/cache"), mount(&id("c"), "/gone")]});
    let view: ContainerView = serde_json::from_value(container(&old, mounts)).unwrap();
    let named = json!({"name": "cache", "bytes": 1, "used_by": [old], "anonymous": false});
    let all = [unnamed(&id("a"), &old), unnamed(&id("b"), &old), named];
    let all = serde_json::from_value::<Vec<_>>(json!(all)).unwrap();
    let known = known(&s.0, &want, Some(&view), &all).unwrap();
    let (kept, set_aside) = taken(known, &want);
    assert_eq!(kept, [mount(&id("b"), "/logs")]);
    assert_eq!(set_aside, [mount(&id("a"), "/data")]);
}

/// The block mounts a volume of its own in the place of the unnamed one: that is set aside, and is back in its place with the
/// old settings. A container that is deleted leaves it for the next one all the same.
#[test]
fn one_set_aside_is_mounted_again_with_the_old_settings() {
    let s = Stack::new("aside");
    let (first, second, third) = (id("01d0"), id("5ea7"), id("7e1d"));
    let here = |id: &str, mounts: Vec<Mount>| {
        on(
            "container.inspect",
            json!({"container": container(id, json!({"mounts": mounts}))}),
        )
    };
    let makes = |id: &str| {
        on(
            "container.create",
            json!({"container": container(id, json!({}))}),
        )
    };
    let named = json!({"name": "shop-db-data", "bytes": 1, "used_by": [], "anonymous": false, "labels": {"dev.doze.stack": "shop"}});
    let all = [unnamed(&data(), &first), named];
    let [stop, remove] = gone();
    let with = s.want(&format!("  volume \"data\" {{ path = \"{DATA}\" }}\n"));
    let without = s.want("");
    let old = here(&first, vec![mount(&data(), DATA)]);
    let fake = s.engine(&[
        old,
        volumes(&all),
        stop.clone(),
        remove.clone(),
        makes(&second),
    ]);
    made(&fake, &with).unwrap();
    assert!(!targets(&asked(&fake)).iter().any(|(n, _)| *n == data()));
    assert_eq!(names(without.1.folder(), "shop-db").unwrap(), [data()]);
    drop(fake);
    let now = here(&second, vec![mount("shop-db-data", DATA)]);
    let fake = s.engine(&[now, volumes(&all), stop, remove.clone(), makes(&third)]);
    made(&fake, &without).unwrap();
    assert_eq!(targets(&asked(&fake)), [(data(), DATA.to_owned())]);
    assert!(names(without.1.folder(), "shop-db").unwrap().is_empty());
    drop(fake);
    let now = here(&third, vec![mount(&data(), DATA)]);
    let fake = s.engine(&[now, volumes(&all), remove]);
    let (_, stay) = super::engine::remove(fake.socket(), &without.0, without.1.folder()).unwrap();
    assert_eq!(stay, [data()]);
    assert_eq!(names(without.1.folder(), "shop-db").unwrap(), [data()]);
}

/// Made and never started, it has data all the same: a reset has to name it.
#[test]
fn what_was_taken_over_is_not_called_new() {
    let s = Stack::new("fresh");
    let (want, _) = s.want("");
    let me = id("5ea7");
    let request = json!({"mounts": [mount(&data(), DATA), mount(&id("e"), "/new")], "labels": {KEPT_LABEL: data()}});
    let has = Has {
        volumes: serde_json::from_value(json!([unnamed(&data(), &me), unnamed(&id("e"), &me)]))
            .unwrap(),
        containers: vec![serde_json::from_value(container(&me, request)).unwrap()],
    };
    let fresh = never_ran(&want, &has, &BTreeSet::new(), false);
    assert_eq!(fresh, ["shop-db".to_owned(), id("e")]);
}

/// What does not read is not passed over: whose data would be lost is not known.
#[test]
fn a_note_that_does_not_read_stops_it() {
    let s = Stack::new("bad");
    let want = s.want("");
    std::fs::create_dir_all(want.1.folder()).unwrap();
    std::fs::write(Path::new(want.1.folder()).join(FILE), "{").unwrap();
    let not = json!({"on": "container.inspect", "frames": [{"err": {"code": "not-found", "message": "no"}}]});
    let fake = s.engine(&[not, volumes(&[])]);
    let why = made(&fake, &want).unwrap_err();
    assert!(why.contains(FILE), "{why}");
}

/// A database that could not be stopped is not killed for a changed setting: the block does not start, and says why.
#[test]
fn a_container_that_does_not_stop_is_not_removed() {
    let s = Stack::new("stop");
    let (old, new) = (id("01d0"), id("5ea7"));
    let stop = json!({"on": "container.stop", "frames": [{"err": {"code": "internal", "message": "it does not stop"}}]});
    let fake = s.engine(&[
        on(
            "container.inspect",
            json!({"container": container(&old, json!({}))}),
        ),
        volumes(&[]),
        stop,
        on("container.remove", json!({"done": {}})),
        on(
            "container.create",
            json!({"container": container(&new, json!({}))}),
        ),
    ]);
    let why = made(&fake, &s.want("  env = { TZ = \"UTC\" }\n")).unwrap_err();
    assert!(why.contains("it does not stop"), "{why}");
    assert!(!fake.ops().iter().any(|o| o == "container.remove"));
}

/// The note is the only word on which volumes hold data: one that does not read is set aside for a person, not deleted.
#[test]
fn a_note_that_does_not_read_is_set_aside() {
    let s = Stack::new("bad");
    let want = s.want("");
    let dir = want.1.folder();
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(FILE), "[{\"typ").unwrap();
    let v: ContainerView = serde_json::from_value(container(&id("01d0"), json!({}))).unwrap();
    super::kept::settle(dir, &v).unwrap();
    assert!(!dir.join(FILE).exists());
    let aside = std::fs::read_to_string(dir.join(format!("{FILE}.bad"))).unwrap();
    assert_eq!(aside, "[{\"typ");
}
