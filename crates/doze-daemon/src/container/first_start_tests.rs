//! The record of what a volume was first filled with, against the scripted engine.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::*;
use doze_containers_client::fake::FakeEngine;
use serde_json::json;
use std::path::PathBuf;

const VOLUME: &str = "shop-db-data";
const NAMES: [&str; 3] = ["DB_USER", "DB_PASSWORD", "DB_NAME"];

/// A stack in a folder of its own, removed when dropped (short: the engine's socket path has a limit).
struct Stack(PathBuf);

impl Stack {
    fn new(tag: &str) -> Stack {
        let d = std::env::temp_dir().join(format!("dzf-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Stack(d)
    }

    fn cfg(&self, env: &str) -> doze_config::Config {
        let src = format!(
            "stack = \"shop\"\ncontainer \"db\" {{\n  image = \"db:1\"\n  env = {{ {env} }}\n  volume \"data\" {{ path = \"/data\" }}\n}}\n"
        );
        self.parse(&src)
    }

    fn parse(&self, src: &str) -> doze_config::Config {
        let path = self.0.join("doze.hcl").to_string_lossy().into_owned();
        let home = self.0.join("h").to_string_lossy().into_owned();
        let env = BTreeMap::from([("DOZE_HOME".to_owned(), home)]);
        crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
            doze_config::parse(src, &path, o, true)
        })
        .unwrap()
    }

    /// The volume made now, for a container with `env`.
    fn begin(&self, env: &str, id: &str) {
        self.made(env, &[(VOLUME, id)]);
    }

    /// A container with `env` made, and `volumes` with it.
    fn made(&self, env: &str, volumes: &[(&str, &str)]) {
        let cfg = self.cfg(env);
        let made = volumes
            .iter()
            .map(|(n, id)| ((*n).to_owned(), (*id).to_owned()))
            .collect();
        self.record(&cfg).begin(&want(&cfg), &made).unwrap();
    }

    fn record(&self, cfg: &doze_config::Config) -> FirstStart {
        FirstStart::of(cfg, "db")
    }

    fn settle(&self) {
        let cfg = self.cfg("");
        self.record(&cfg).settle(&want(&cfg), None, true).unwrap();
    }

    /// What is said to have changed while the engine has the volume with the id `has`.
    fn changed(&self, env: &str, has: Option<&str>) -> Vec<String> {
        self.changed_in(&self.cfg(env), has)
    }

    fn changed_in(&self, cfg: &doze_config::Config, has: Option<&str>) -> Vec<String> {
        let labels = has.map(|id| json!({VOLUME_LABEL: id})).unwrap_or(json!({}));
        let list = json!({"on": "volume.list", "frames": [{"ok": {"volumes": [
            {"name": VOLUME, "bytes": 9, "used_by": [], "anonymous": false, "labels": labels}]}}]});
        let script = format!(
            "{}\n{list}",
            r#"{"hello": {"proto": 1, "version": "0.1.0"}}"#
        );
        let socket = crate::container::engine_socket(Path::new(&cfg.home));
        let fake = FakeEngine::start(socket.parent().unwrap(), &script).unwrap();
        let said = changed(cfg, "db", "/data", &NAMES);
        drop(fake);
        said
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn want(cfg: &doze_config::Config) -> Want {
    let i = cfg.instance("db").unwrap();
    Want::new(cfg, i, i.container().unwrap())
}

const OLD: &str = r#"DB_USER = "app", DB_PASSWORD = "hunter2", OTHER = "a""#;
const NEW: &str = r#"DB_USER = "app", DB_PASSWORD = "swordfish", OTHER = "b""#;

#[test]
fn only_a_variable_read_once_that_has_changed_is_named() {
    let s = Stack::new("named");
    s.begin(OLD, "v1");
    s.settle();
    for (env, want) in [
        (OLD, vec![]),
        (NEW, vec!["DB_PASSWORD"]),
        (r#"DB_USER = "me", DB_NAME = "x""#, NAMES.to_vec()),
    ] {
        assert_eq!(s.changed(env, Some("v1")), want, "{env}");
    }
}

#[test]
fn nothing_is_said_where_nothing_is_kept_or_known() {
    let s = Stack::new("silent");
    assert!(s.changed(NEW, Some("v1")).is_empty(), "no record");
    s.begin(OLD, "v1");
    assert!(s.changed(NEW, Some("v1")).is_empty(), "never ready");
    s.settle();
    assert!(s.changed(NEW, Some("v2")).is_empty(), "another volume");
    assert!(s.changed(NEW, None).is_empty(), "a volume with no id");
    let cfg = s.cfg(NEW);
    assert!(
        changed(&cfg, "db", "/data", &NAMES).is_empty(),
        "no engine answers"
    );
    // The value of a module's attribute is not known to a config read without its modules.
    let reads = format!(
        "{}\nmodule \"m\" {{ type = \"x\" }}\n",
        "stack = \"shop\"\ncontainer \"db\" {\n  image = \"db:1\"\n  env = { DB_PASSWORD = module.m.url }\n  volume \"data\" { path = \"/data\" }\n}"
    );
    if let Ok(cfg) = std::panic::catch_unwind(|| s.parse(&reads)) {
        assert!(s.changed_in(&cfg, Some("v1")).is_empty(), "a module's");
    }
}

#[test]
fn a_first_start_that_failed_holds_no_one_to_its_values() {
    let s = Stack::new("again");
    s.begin(r#"DB_USER = "app""#, "v1");
    // The image refused to start without a password: one is written, and the container is made again.
    s.made(OLD, &[]);
    s.settle();
    assert!(s.changed(OLD, Some("v1")).is_empty());
    assert_eq!(s.changed(NEW, Some("v1")), ["DB_PASSWORD"]);
}

#[test]
fn a_settled_record_outlives_the_container_and_not_the_volume() {
    let s = Stack::new("reset");
    s.begin(OLD, "v1");
    s.settle();
    s.made(NEW, &[]);
    s.settle();
    assert_eq!(s.changed(NEW, Some("v1")), ["DB_PASSWORD"], "still so");
    // A reset: the volume is another.
    s.begin(NEW, "v2");
    s.settle();
    assert!(s.changed(NEW, Some("v2")).is_empty());
    assert_eq!(s.changed(OLD, Some("v2")), ["DB_PASSWORD"]);
}

/// What is in a volume is of the image that was ready on it, and not of one that doze.hcl names since, or that never came up.
#[test]
fn a_volume_is_of_the_image_that_was_last_ready_on_it() {
    let s = Stack::new("wrote");
    let mut now = want(&s.cfg(OLD));
    let record = s.record(&s.cfg(OLD));
    let by = |id: &str| record.written_by(&[(VOLUME, id)]).map(|(image, _)| image);
    let ran = |image: &str, id: &str| Ran {
        image: image.into(),
        digest: "sha256:a".into(),
        run: String::new(),
        volumes: BTreeMap::from([(VOLUME.to_owned(), id.to_owned())]),
    };
    s.begin(OLD, "v1");
    assert_eq!(by("v1"), None, "nothing was ready");
    record
        .settle(&now, Some(&ran("db:17", "v1")), true)
        .unwrap();
    now.image = "db:18".into();
    record.begin(&now, &BTreeMap::new()).unwrap();
    assert_eq!(by("v1").as_deref(), Some("db:17"), "18 never came up");
    assert_eq!(by("v2"), None, "another volume");
    // A copy of it takes that along.
    let copies = record.of_copies(&[("data", VOLUME)]);
    record
        .settle(&now, Some(&ran("db:18", "v1")), true)
        .unwrap();
    assert_eq!(by("v1").as_deref(), Some("db:18"));
    record.restored(&[("data", VOLUME, "v3")], &copies).unwrap();
    assert_eq!(by("v3").as_deref(), Some("db:17"));
    // One that the engine says nothing of may have been written by any.
    record.settle(&now, None, true).unwrap();
    assert_eq!(by("v3"), None);
}

/// A volume from before doze kept a record: its next start says whose it is, and nothing of its values.
#[test]
fn a_volume_without_a_record_has_one_once_something_was_ready_on_it() {
    let s = Stack::new("older");
    let ran = Ran {
        image: "db:1".into(),
        digest: String::new(),
        run: String::new(),
        volumes: BTreeMap::from([(VOLUME.to_owned(), "v1".to_owned())]),
    };
    let record = s.record(&s.cfg(OLD));
    record.settle(&want(&s.cfg(OLD)), Some(&ran), true).unwrap();
    let by = record.written_by(&[(VOLUME, "v1")]).unwrap();
    assert_eq!(by.0, "db:1");
    assert!(s.changed(NEW, Some("v1")).is_empty(), "not known");
    let two = [(VOLUME, "v1"), ("shop-db-more", "v2")];
    assert_eq!(record.written_by(&two), None, "of one of them");
}

#[test]
fn no_value_is_in_the_record_and_only_its_owner_reads_it() {
    use std::os::unix::fs::PermissionsExt;
    let s = Stack::new("secret");
    s.begin(OLD, "v1");
    s.settle();
    let file = s.record(&s.cfg(OLD)).0;
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("DB_PASSWORD") && !text.contains("hunter2"));
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    // The same value in another volume has another hash.
    let one = hashed("v1", &want(&s.cfg(OLD)));
    let two = hashed("v2", &want(&s.cfg(OLD)));
    assert_ne!(one["DB_PASSWORD"], two["DB_PASSWORD"]);
}

#[test]
fn a_restored_volume_was_filled_with_what_its_copy_says() {
    let s = Stack::new("restored");
    s.begin(OLD, "v1");
    s.settle();
    let record = s.record(&s.cfg(OLD));
    let copies = record.of_copies(&[("data", VOLUME), ("none", "shop-db-none")]);
    assert_eq!(copies.as_object().unwrap().len(), 1, "{copies}");
    // The login was changed and the data with it, and then the copy was put back, under another word.
    s.begin(NEW, "v2");
    s.settle();
    record.restored(&[("data", VOLUME, "v3")], &copies).unwrap();
    assert_eq!(s.changed(NEW, Some("v3")), ["DB_PASSWORD"]);
    assert!(s.changed(OLD, Some("v3")).is_empty());
    // A copy of the copy says the same.
    let again = record.of_copies(&[("data", VOLUME)]);
    record.restored(&[("data", VOLUME, "v4")], &again).unwrap();
    assert_eq!(s.changed(NEW, Some("v4")), ["DB_PASSWORD"]);
    // One that says nothing leaves nothing of the volume before.
    let none = serde_json::Value::Null;
    record.restored(&[("data", VOLUME, "v5")], &none).unwrap();
    assert!(s.changed(OLD, Some("v5")).is_empty());
    assert!(record.of_copies(&[("data", VOLUME)]).is_null());
}
