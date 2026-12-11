//! The Rust kvrocks module against the Go one's recorded answers (tools/module-oracle): the same refusals, URLs and
//! plans on every case, but for one improvement, and that is not waved through: each differing case must differ in it
//! and no other way. (The config file it writes is covered by the unit tests in src/conf.rs, ported from Go's.)
//! - Readiness: Go counted kvrocks ready when its socket accepted, before it could take a stop; Rust asks the server
//!   whether it has finished starting, with the module's own program (src/ready.rs).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use doze_module_test::{Harness, oracle};
use serde_json::{Value, json};

const CORPUS: &str = include_str!("../../../tools/module-oracle/corpus.jsonl");
const GOLDEN: &str = include_str!("../../../tools/module-oracle/golden.jsonl");

/// Go's answer with Rust's readiness check put in its place, once that check is shown to be the improvement: this
/// program's `__ready` on the socket Go waited for and the instance's kvrocks.conf.
fn improved(go: &Value, rust: &Value) -> Value {
    let mut go = go.clone();
    let socket = go["plan"][0]["ready"].as_str().unwrap();
    let socket = socket.strip_prefix("socket ").expect(socket);
    let name = go["plan"][0]["name"].as_str().unwrap();
    let ready = rust["plan"][0]["ready"].as_str().unwrap();
    let (program, rest) = ready
        .strip_prefix("exec ")
        .and_then(|r| r.split_once(" __ready "))
        .expect(ready);
    assert!(program.ends_with("doze-module-kvrocks"), "{ready}");
    assert_eq!(
        rest,
        format!("unix:{socket} /tmp/dzo/d/{name}/kvrocks.conf"),
        "{ready}"
    );
    go["plan"][0]["ready"] = json!(ready);
    go
}

#[tokio::test(flavor = "current_thread")]
async fn answers_as_the_go_module_did_except_for_the_readiness_check() {
    let m = Harness {
        program: env!("CARGO_BIN_EXE_doze-module-kvrocks").into(),
        engine: "kvrocks".into(),
        bin_dir: "/tc/bin".into(),
        full: "9.9.9".into(),
    }
    .module()
    .await
    .unwrap();
    let diffs = oracle::compare(&m, "kvrocks", CORPUS, GOLDEN, &[]).await;
    assert!(!diffs.is_empty(), "the improvement must show");
    for d in &diffs {
        assert_eq!(
            improved(&d.go, &d.rust),
            d.rust,
            "{} differs beyond the readiness check",
            d.id
        );
    }
}
