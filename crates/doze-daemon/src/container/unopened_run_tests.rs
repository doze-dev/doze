//! The remark on a port that nothing opens, from the scripted engine to the view: when it comes, and when it goes.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::begin;
use crate::container::ContainerPlanner;
use crate::container::truth::{Heard, Seen};
use crate::container::truth_run::hear;
use doze_containers_client::fake::FakeEngine;
use doze_engine::{Engine, Service};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

const QUEUE: &str = r#"
stack = "shop"
container "queue" {
  image = "rabbitmq:4"
  port  = 5672
  port "web" { port = 15672 }
}
"#;

pub(in crate::container) fn planner(dir: &Path) -> Arc<ContainerPlanner> {
    let path = dir.join("doze.hcl").to_string_lossy().into_owned();
    let home = dir.join("home").to_string_lossy().into_owned();
    let env = BTreeMap::from([("DOZE_HOME".to_owned(), home)]);
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(QUEUE, &path, o, false)
    })
    .unwrap();
    let i = cfg.instance("queue").unwrap().clone();
    let p = ContainerPlanner::new(&cfg, &i, "doze".into()).unwrap();
    Arc::new(ContainerPlanner {
        socket: dir.join("run/engine.sock"),
        ..p
    })
}

/// An engine whose queue listens on each of `looks` in turn, and is ready when it is waited for.
pub(in crate::container) fn engine(dir: &Path, looks: &[&[u16]]) -> FakeEngine {
    let mut script = r#"{"hello": {"proto": 1, "version": "0.1.3"}}"#.to_owned();
    let last = looks.last().map(|l| ("container.ready", *l));
    let looks = looks.iter().map(|l| ("container.inspect", *l));
    for (op, listening) in looks.chain(last) {
        let view = json!({"id": "5".repeat(64), "name": "shop-queue", "image": "rabbitmq:4",
            "image_digest": format!("sha256:{}", "b".repeat(64)), "phase": "running", "created_ms": 1,
            "request": {"labels": {"dev.doze.stack": "shop", "dev.doze.block": "queue"}},
            "sleep": {"rule": "never"}, "listening": listening});
        let line = json!({"on": op, "frames": [{"ok": {"container": view}}]});
        script.push_str(&format!("\n{line}"));
    }
    FakeEngine::start(&dir.join("run"), &script).unwrap()
}

/// What the snapshot has of the port `web`.
fn said(e: &Engine, p: &Arc<ContainerPlanner>) -> u16 {
    let web = doze_control::PortView {
        name: "web".into(),
        ..Default::default()
    };
    let labels = crate::view::Labels {
        ports: vec![web],
        ..Default::default()
    };
    let labels = BTreeMap::from([("queue".to_owned(), labels)]);
    let around = crate::view::Around::default();
    let views = crate::view::snapshot(e, &labels, std::slice::from_ref(p), &around);
    assert!(views[0].checks.is_empty() && views[0].last_error.is_empty());
    views[0].ports[0].unopened
}

#[tokio::test]
async fn the_remark_comes_after_its_time_and_goes_once_the_port_listens() {
    let dir = std::env::temp_dir().join(format!("dzup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.as_path();
    let p = planner(dir);
    let e = Engine::builder("shop", dir.join("home/projects/shop"))
        .home(dir.join("home"))
        .service(Service::planned("queue", p.clone()))
        .build()
        .unwrap();
    let main: &[u16] = &[5672];
    let fake = engine(dir, &[main, main, &[5672, 15672]]);
    let shut = || Heard {
        shut: vec![15672],
        ..Heard::from(Seen::Awake)
    };
    p.heard(shut());
    begin(&e, &p, Duration::from_millis(20));
    assert_eq!(said(&e, &p), 0, "it has its time first");
    while said(&e, &p) == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(said(&e, &p), 15672);
    // The engine says that it listens now.
    hear(&e, &p).await;
    assert_eq!(said(&e, &p), 0);
    // Asleep it says nothing, and awake again the port has its time again.
    p.heard(shut());
    assert_eq!(said(&e, &p), 15672);
    p.heard(Seen::Asleep);
    assert_eq!(said(&e, &p), 0);
    p.heard(shut());
    assert_eq!(said(&e, &p), 0);
    let asked = fake.seen();
    let only = ["stats", "container.inspect"];
    assert!(
        asked.iter().all(|l| only.iter().any(|op| l.contains(op))),
        "looking wakes nothing: {asked:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
