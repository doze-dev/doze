//! A stack that last ran with an older doze: its records say less, and what they do not say is no reason to ask a person
//! anything, or to stay silent where they do say it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
// No daemon runs here, so what asks for one's socket is not used.
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use doze_projects::StackKey;
use serde_json::{Value, json};
use std::path::Path;

const SHOP: &str = "stack = \"shop\"\n
container \"db\" {\n  image = \"postgres:17\"\n  port = 7700\n  volume \"data\" {\n    path = \"/var/lib/postgresql/data\"\n  }\n}\n
container \"cache\" {\n  image = \"valkey/valkey:9\"\n  port = 7701\n}\n
container \"search\" {\n  image = \"opensearch:3\"\n  port = 7702\n  shared = true\n}\n
app \"web\" {\n  run = \"true\"\n}\n";

struct Older {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
}

impl Older {
    fn new(hcl: &str) -> Older {
        let (sb, mut host, _) = setup::prepare(&[]);
        // Nothing starts here: what comes after the questions is the refusal to run no program.
        host.daemon_exe = None;
        std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
        Older { sb, host }
    }

    /// What it leaves of a stack called `name` in `folder`: no number of the folder, no stack names or images beside the
    /// places, no note of the last container.
    fn ran(&self, folder: &Path, name: &str) -> StackKey {
        let config = folder.join("doze.hcl");
        let key = StackKey::for_config(&self.sb.home(), &config);
        for block in ["db", "cache"] {
            std::fs::create_dir_all(key.dir().join("clusters").join(block)).unwrap();
        }
        std::fs::create_dir_all(key.dir().join("run")).unwrap();
        let write = |file: &str, v: Value| {
            std::fs::write(key.dir().join(file), v.to_string()).unwrap();
        };
        write(
            "project.json",
            json!({"schema": 1, "config": config, "name": name, "last_up": "2026-12-27T09:00:00Z"}),
        );
        write(
            "run/places.json",
            json!({"db": "own", "cache": "own", "search": "opensearch-3"}),
        );
        // It was on another volume once, with the version of then.
        write(
            "clusters/db/first-start.json",
            json!({
                "shop-db-before": {"id": "v0", "settled": true, "image": "postgres:15"},
                "shop-db-data": {"id": "v1", "settled": true, "image": "docker.io/library/postgres:17",
                    "digest": "sha256:aa", "values": {"POSTGRES_PASSWORD": "00"}},
            }),
        );
        key
    }

    fn doze(&self, args: &[&str]) -> fixture::Ran {
        fixture::run(&self.sb, &self.host, Terminals::default(), false, args)
    }

    fn up(&self, more: &[&str]) -> (u8, Value) {
        let r = self.doze(&[&["--json", "-y", "up"], more].concat());
        (r.code, serde_json::from_str(&r.stdout).unwrap())
    }
}

#[test]
fn an_unchanged_stack_starts_without_a_question() {
    let o = Older::new(SHOP);
    o.ran(&o.sb.project(), "shop");
    // Another project of the same blocks was deleted since.
    o.ran(&o.sb.root.join("deleted"), "trial");
    // The shared one was given another version by a project that uses it too: that is that question's to ask.
    let shared = doze_projects::shared::key(&o.sb.home());
    let its = shared.dir().join("clusters/opensearch-3");
    std::fs::create_dir_all(&its).unwrap();
    let v2 = json!({"v": {"id": "v", "settled": true, "image": "opensearch:2"}});
    std::fs::write(its.join("first-start.json"), v2.to_string()).unwrap();

    let lint = o.doze(&["lint", "--to-start"]);
    assert_eq!(lint.code, 0, "{}{}", lint.stdout, lint.stderr);
    let (code, plan) = o.up(&["--dry-run"]);
    assert_eq!(code, 0, "{plan}");
    assert!(!plan.to_string().contains("\"ask "), "{plan}");
    assert_eq!(plan.get("data_warnings"), None, "{plan}");
    let (code, v) = o.up(&[]);
    assert_ne!(code, 9, "{v}");
    for asks in ["data_asks", "old_folder", "differs"] {
        assert_eq!(v["error"].get(asks), None, "{v}");
    }
    assert_eq!(v.get("data_warnings"), None, "{v}");
}

/// An older project in the same folder's place, surely this one: its app has data there, and its containers in the engine.
#[cfg(unix)]
#[test]
fn a_moved_stack_with_containers_says_that_they_go_on() {
    let o = Older::new(SHOP);
    let old = o.ran(&o.sb.project(), "shop");
    let data = old.dir().join("clusters/web");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("upload"), "x").unwrap();
    let here = o.sb.root.join("elsewhere");
    let config = o.sb.project().join("doze.hcl");
    doze_projects::update(old.dir(), |p| {
        doze_projects::moved::note_folder(p, &config);
    })
    .unwrap();
    std::fs::rename(o.sb.project(), &here).unwrap();
    let up =
        |args: &[&str]| fixture::run_in(&o.sb, &o.host, Terminals::default(), false, &here, args);
    let r = up(&["--json", "-y", "up"]);
    let v: Value = serde_json::from_str(&r.stdout).unwrap();
    let old = &v["error"]["old_folder"];
    assert_eq!(
        (&old["blocks"], &old["containers_stay"]),
        (&json!(["web"]), &json!(true)),
        "{v}"
    );
    let said = up(&["up"]).stderr;
    assert!(
        said.contains("containers go on with the data they have"),
        "{said}"
    );
}

/// What the records do say is not lost on them.
#[test]
fn another_major_version_is_asked_about() {
    let o = Older::new(&SHOP.replace("postgres:17", "postgres:18"));
    o.ran(&o.sb.project(), "shop");
    let (code, v) = o.up(&[]);
    assert_eq!(code, 9, "{v}");
    let asks = v["error"]["data_asks"].to_string();
    assert!(
        asks.contains("last used by docker.io/library/postgres:17"),
        "{asks}"
    );
}

/// A folder without a `stack` in its doze.hcl was renamed, and the stack with it: its containers are called after the old
/// name, and that is asked about before its records are taken over.
#[test]
fn the_name_that_the_containers_have_is_asked_about_before_anything_moves() {
    let o = Older::new(&SHOP.replace("stack = \"shop\"", "stack = \"market\""));
    let old = o.ran(&o.sb.root.join("shop"), "shop");
    let (code, v) = o.up(&["--take-data"]);
    assert_eq!(code, 9, "{v}");
    assert!(
        old.dir().join("clusters/db/first-start.json").exists(),
        "{v}"
    );
    let asks = v["error"]["data_asks"].to_string();
    assert!(asks.contains("the stack was called shop"), "{asks}");
    let shown = v["error"]["data_asks"].to_string();
    let (code, v) = o.up(&["--take-data", "--data-agreed-as", &shown]);
    assert!(code != 9 && !old.dir().exists(), "{v}");
    // Said again, for a question that came after it: it is done.
    assert_ne!(o.up(&["--take-data"]).0, 2);
}
