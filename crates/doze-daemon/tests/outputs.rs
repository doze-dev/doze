//! The `outputs` op: what the daemon's config evaluated for each `output` block, sent as it is (what is shown of a
//! sensitive value is the client's to decide), in the order doze.hcl declares them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)] // test code

use doze_control::{Op, OutputView, Request};
use doze_daemon::{Daemon, StackInfo};
use doze_engine::Engine;
use std::collections::BTreeMap;

fn view(name: &str, value: &str, sensitive: bool) -> OutputView {
    OutputView {
        name: name.into(),
        value: value.into(),
        description: String::new(),
        sensitive,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_daemon_answers_with_its_configs_outputs() {
    let dir = std::env::temp_dir().join(format!("dzd-outputs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let e = Engine::builder("t", &dir).build().unwrap();
    let sock = dir.join("run/doze.admin.sock");
    let outputs = vec![
        view("db_url", "postgres://localhost/app", false),
        view("token", "t0ps3cret", true),
    ];
    let info = StackInfo {
        outputs: outputs.clone(),
        ..StackInfo::default()
    };
    let d = Daemon::at(e, BTreeMap::new(), info, sock.clone());
    let s = match d.serve() {
        Err(err) if err.kind() == std::io::ErrorKind::Unsupported => return,
        s => s.unwrap(),
    };
    let asked = tokio::task::spawn_blocking(move || {
        let conn = doze_control::Client::socket(&sock).dial().unwrap();
        conn.call(Request::op(Op::Outputs)).unwrap()
    })
    .await
    .unwrap();
    assert!(asked.ok);
    assert_eq!(asked.outputs, outputs);
    s.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
