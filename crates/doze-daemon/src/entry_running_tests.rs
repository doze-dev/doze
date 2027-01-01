//! What a daemon does with the first starts that a killed one left, before it stops what else that left.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::container::reset_tests::{HELLO, HERE, OURS, always, done, volume, volumes};
use crate::share::fake::{daemon, folder};
use doze_containers_client::fake::FakeEngine;
use doze_control::Op;
use serde_json::json;
use std::collections::BTreeSet;

const DATA: &str = "shared.db.data";

/// What the engine of the doze home `home` says of db, whose check is `ready`, for which its port has to listen, and which was
/// made from `spec`.
fn engine(home: &std::path::Path, port: u16, ready: &str, spec: &str) -> FakeEngine {
    let labels = json!({"dev.doze.stack": "shared", "dev.doze.block": "db", crate::container::SPEC_LABEL: spec});
    let mount =
        json!({"Volume": {"name": DATA, "target": "/data", "read_only": false, "nocopy": false}});
    let listening: &[u16] = if ready == "ready" { &[port] } else { &[] };
    let digest = format!("sha256:{}", "b".repeat(64));
    let runs = json!({"ok": {"container": {"id": OURS, "name": "shared.db", "image": "echo:1", "image_digest": digest,
        "phase": "running", "created_ms": 1, "started_ms": 2, "listening": listening, "platform": HERE,
        "ready": {"state": ready, "probe": "tcp", "within_ms": 1000},
        "request": {"labels": labels, "mounts": [mount]}, "sleep": {"rule": "never"}}}});
    let lines = [
        HELLO.to_owned(),
        always("container.inspect", &runs),
        always("container.ready", &runs),
        always("volume.list", &volumes(&[volume(DATA, labels, &[OURS])])),
        always("container.sleep", &done()),
    ];
    let socket = crate::container::engine_socket(home);
    FakeEngine::start(socket.parent().unwrap(), &lines.join("\n")).unwrap()
}

/// The daemon of the shared containers has none of them at that moment: it knows them by its record.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_first_start_of_a_shared_container_goes_on_and_nobody_waits_for_it() {
    let s = daemon(&folder("killed")).await;
    s.told(Op::ShareJoin, "db", "shop").await;
    let port = s.port;
    let dir = s.stopped().await;
    let mut cfg = crate::share::fake::host(&dir.join("home"));
    cfg.data_dir = dir.to_string_lossy().into_owned();
    let all = known_before(&cfg, &crate::container::Containers::default()).await;
    let names: Vec<&str> = all.iter().map(|p| p.want().block.as_str()).collect();
    assert_eq!(names, ["db"]);

    let state = std::path::PathBuf::from(cfg.cluster_dir("db"));
    std::fs::create_dir_all(&state).unwrap();
    let noted = json!({DATA: {"id": DATA, "settled": false, "first": "begun", "keeps": "sets-up", "run": format!("{OURS}/2")}});
    let file = state.join("first-start.json");
    std::fs::write(&file, noted.to_string()).unwrap();
    let (home, spec) = (dir.join("home"), all[0].want().fingerprint());
    let ours = BTreeSet::from(["db".to_owned()]);
    {
        let _fake = engine(&home, port, "starting", &spec);
        let begun = std::time::Instant::now();
        first_starts_left(all.clone(), &ours, &dir).await;
        assert!(begun.elapsed() < crate::container::LEFT_WAITS / 4);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), noted.to_string());
    }
    let _fake = engine(&home, port, "ready", &spec);
    let settled = || {
        let noted = std::fs::read_to_string(&file).unwrap();
        let noted: serde_json::Value = serde_json::from_str(&noted).unwrap();
        noted[DATA]["settled"] == true
    };
    // It had no process of this one.
    first_starts_left(all.clone(), &BTreeSet::new(), &dir).await;
    assert!(!settled());
    first_starts_left(all, &ours, &dir).await;
    assert!(settled());
    let _ = std::fs::remove_dir_all(&dir);
}
