//! What is shown of a block that holds a secret (`src/shown.rs`): a `sensitive` variable's value, or the URL of this
//! stack's part of a shared container. Each text of the block is shown as doze.hcl writes it, a load's errors and
//! warnings too, while the block itself has the value.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod support;
#[path = "support/world.rs"]
mod world;

use doze_config::stack::{Wiring, to_stack};
use doze_config::{Joined, NoShares, SharedImage, Shares, Who};
use std::collections::BTreeMap;
use world::World;

const PW: &str = "variable \"pw\" {\n  default   = \"hunter2x\"\n  sensitive = true\n}\nlocals {\n  auth = \"-a ${var.pw}\"\n}\n";

struct Shared;

impl Shares for Shared {
    fn join(&self, _: Who<'_>, _: &SharedImage) -> Result<Option<Joined>, String> {
        Ok(Some(Joined {
            address: "postgres-18.shared.doze:5432".into(),
            url: "postgres://market:hunter2x@postgres-18.shared.doze:5432/market".into(),
        }))
    }
}

/// Every text a command or a container is made from, with a secret in it one way or another.
const BLOCKS: &str = r#"
container "db" {
  image  = "postgres:18"
  shared = true
}
service "api" {
  run      = "api --db ${container.db.url} ${local.auth}"
  setup    = ["migrate ${container.db["url"]}", "echo plain"]
  on_ready = ["seed ${var.pw}"]
  stop     = ["stop ${var.pw}"]
  ready    = exec("check ${var.pw}")
  port     = 8080
  url      = "http://me:${var.pw}@$HOST:$PORT/ui"
}
container "cache" {
  image   = "registry.example/${var.pw}/cache:1"
  command = ["serve", "--password", var.pw]
  port    = 6379
  url     = "redis://:${urlencode(var.pw)}@$HOST:$PORT"
  ready   = exec("ping -a ${var.pw}")
}
task "each" {
  run = "for ${join(",", [container.db.url])}"
}
service "plain" {
  run = "serve --port 1"
}
"#;

#[test]
fn every_text_with_a_secret_is_shown_as_it_is_written() {
    let cfg = World::new()
        .load(&format!("{PW}{BLOCKS}"), &Shared)
        .unwrap();
    let api = cfg.instance("api").unwrap();
    let c = api.command().unwrap();
    assert!(c.run.contains("hunter2x"), "what runs has the value");
    assert_eq!(
        api.run_shown(),
        "api --db ${container.db.url} ${local.auth}",
        "the line as doze.hcl has it"
    );
    let shown = |text: &str| api.shown.text(text).into_owned();
    assert_eq!(shown(&c.setup[0]), "migrate ${container.db[\"url\"]}");
    assert_eq!(shown(&c.setup[1]), "echo plain");
    for (text, want) in [
        (&c.on_ready[0], "seed ${var.pw}"),
        (&c.stop[0], "stop ${var.pw}"),
        (&c.ready.as_ref().unwrap().arg, "check ${var.pw}"),
    ] {
        assert_eq!(shown(text), want);
    }
    assert_eq!(
        shown(&format!("setup {:?} exited with status 1", c.setup[0])),
        "setup \"migrate ${container.db[\"url\"]}\" exited with status 1",
        "a message that quotes it"
    );
    assert_eq!(
        api.url_shown("api.market.doze:8080").unwrap(),
        "http://me:${var.pw}@api.market.doze:8080/ui"
    );

    let cache = cfg.instance("cache").unwrap();
    assert_eq!(cache.run_shown(), "registry.example/${var.pw}/cache:1");
    let k = cache.container().unwrap();
    let command = format!("{:?}", k.command);
    assert!(command.contains("hunter2x"));
    assert!(!cache.shown.text(&command).contains("hunter2x"));
    assert_eq!(
        cache.url_shown("a:1").unwrap(),
        "redis://:${urlencode(var.pw)}@a:1"
    );
    let each = cfg.instance("each").unwrap();
    assert_eq!(each.run_shown(), "for ${join(\",\", [container.db.url])}");

    let plain = cfg.instance("plain").unwrap();
    assert!(plain.shown.is_empty());
    assert_eq!(plain.run_shown(), "serve --port 1");
    assert_eq!(plain.url_shown("a:1"), None);
}

/// The engine is handed the value to run and the way to show it.
#[test]
fn the_engine_shows_what_it_says_of_a_service_the_same_way() {
    let cfg = World::new()
        .load(&format!("{PW}{BLOCKS}"), &Shared)
        .unwrap();
    let planner = |_: &doze_config::Instance| -> std::sync::Arc<dyn doze_engine::Planner> {
        panic!("no module, and no container is planned here")
    };
    let mut cfg = cfg;
    cfg.instances.retain(|i| i.name != "cache");
    let w = Wiring {
        planner: &planner,
        outside: &|_| None,
        extra_env: BTreeMap::new(),
        fetch: None,
    };
    let stack = to_stack(&cfg, &w);
    let api = stack.service("api").unwrap();
    assert_eq!(
        api.shown.text("stop hunter2x: exit 1".into()),
        "stop ${var.pw}: exit 1"
    );
    assert!(!format!("{:?}", api.shown).contains("hunter2x"));
    let plain = stack.service("plain").unwrap();
    assert_eq!(plain.shown.text("hunter2x".into()), "hunter2x");
}

#[test]
fn a_load_that_fails_or_warns_quotes_no_secret() {
    let w = World::new();
    for (block, what) in [
        (
            "service \"a\" {\n  run  = \"x\"\n  port = 1\n  url = var.pw\n}\n",
            "url",
        ),
        (
            "service \"a\" {\n  run  = \"x\"\n  port = 1\n  url = \"${var.pw} $HOST\"\n}\n",
            "url",
        ),
        (
            "app \"a\" {\n  run  = \"x\"\n  ready_timeout = var.pw\n}\n",
            "ready_timeout",
        ),
        (
            "app \"a\" {\n  run  = \"x\"\n  sleep = var.pw\n}\n",
            "sleep",
        ),
        (
            "container \"a\" {\n  image = \"x\"\n  platform = \"${var.pw}/?\"\n}\n",
            "platform",
        ),
        (
            "container \"a\" {\n  shared = true\n  image = \"${var.pw}\"\n}\n",
            "image",
        ),
    ] {
        for shape in [true, false] {
            let src = format!("{PW}{block}");
            let r = if shape {
                w.shape(&src, &NoShares)
            } else {
                w.load(&src, &NoShares)
            };
            let e = r.map(|_| ()).unwrap_err();
            let all = format!("{e} {e:?}");
            assert!(!all.contains("hunter2x"), "{what}: {all}");
        }
    }
    // A folder that is not there is a warning, which names it.
    let src = format!("{PW}app \"a\" {{\n  run = \"x\"\n  dir = \"at/${{var.pw}}\"\n}}\n");
    let cfg = w.load(&src, &NoShares).unwrap();
    let said = cfg.warnings.join("\n");
    assert!(said.contains("does not exist"), "{said}");
    assert!(!said.contains("hunter2x"), "{said}");
}
