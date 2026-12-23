//! The stack's engine and a real containers engine together: a block is woken through its planner and `doze __container`,
//! and asked for a query the moment the wake answers. Run by hand against a throwaway engine, never one in use:
//!
//! ```sh
//! doze-containersd --data $D/data --run $D/run --assets $SET --no-names --idle-exit-secs never &
//! cargo build -p doze-cli
//! DOZE_READY_SOCKET=$D/run/engine.sock DOZE_READY_DOZE=target/debug/doze \
//!   cargo test -p doze-daemon ready_by_hand -- --ignored --nocapture
//! ```
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use super::ContainerPlanner;
use super::truth_run::follow;
use doze_engine::events::Cause;
use doze_engine::{Engine, Service};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The block `name` of `src`, on the engine at `socket`.
fn planner(dir: &Path, name: &str, src: &str) -> ContainerPlanner {
    let env = BTreeMap::from([(
        "DOZE_HOME".to_owned(),
        dir.join("home").to_string_lossy().into_owned(),
    )]);
    let path = dir.join("doze.hcl").to_string_lossy().into_owned();
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(src, &path, o, false)
    })
    .unwrap();
    let i = cfg.instance(name).unwrap().clone();
    let doze = PathBuf::from(std::env::var("DOZE_READY_DOZE").unwrap());
    ContainerPlanner {
        socket: std::env::var("DOZE_READY_SOCKET").unwrap().into(),
        ..ContainerPlanner::new(&cfg, &i, doze.canonicalize().unwrap()).unwrap()
    }
}

/// Postgres's answer to a startup packet: `R` (come in) or its refusal.
fn postgres_answers(at: &str) -> Result<(), String> {
    let mut c = std::net::TcpStream::connect(at).map_err(|e| e.to_string())?;
    c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let body = b"\x00\x03\x00\x00user\0postgres\0\0";
    let len = u32::try_from(body.len() + 4).unwrap().to_be_bytes();
    c.write_all(&[&len[..], &body[..]].concat())
        .map_err(|e| e.to_string())?;
    let mut said = [0u8; 256];
    let n = c.read(&mut said).map_err(|e| e.to_string())?;
    match said.first() {
        Some(b'R') if n > 0 => Ok(()),
        _ => Err(String::from_utf8_lossy(said.get(..n).unwrap()).into_owned()),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a throwaway containers engine: see the comment"]
async fn a_wake_answers_when_the_program_does() {
    let dir = std::env::temp_dir().join(format!("dzrh-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pg = |name: &str, ready: &str| {
        format!(
            "stack = \"proof\"\ncontainer \"{name}\" {{\n  image = \"postgres:17\"\n  port = 5432\n  env = {{ POSTGRES_HOST_AUTH_METHOD = \"trust\" }}\n{ready}}}\n"
        )
    };
    let exec = "  ready = exec(\"pg_isready -h 127.0.0.1\")\n";
    let never = "  ready = exec(\"false\")\n  ready_timeout = \"3s\"\n";
    let blocks = [
        ("plain", pg("plain", "")),
        ("exec", pg("exec", exec)),
        ("never", pg("never", never)),
    ];
    let all: Vec<Arc<ContainerPlanner>> = blocks
        .iter()
        .map(|(n, src)| Arc::new(planner(&dir, n, src)))
        .collect();
    let mut b = Engine::builder("proof", &dir);
    for p in &all {
        b = b.service(Service::planned(&p.want.block, p.clone()));
    }
    let e = b.build().unwrap();
    let _follower = follow(&e, &all);
    for name in ["plain", "exec"] {
        for round in 0..5 {
            let t = Instant::now();
            let at = e.wake(name, Cause::Connection).await.unwrap().backend;
            let ready = t.elapsed();
            let got = tokio::task::spawn_blocking(move || postgres_answers(&at))
                .await
                .unwrap();
            println!("{name} {round}: awake after {ready:?}, a query then: {got:?}");
            assert!(got.is_ok() || name == "plain", "{got:?}");
            e.stop(name, Cause::None).await.unwrap();
        }
    }
    let t = Instant::now();
    let why = e.wake("never", Cause::Connection).await.unwrap_err();
    let first = why.to_string().lines().next().unwrap().to_owned();
    println!("never: {first} after {:?}", t.elapsed());
    assert!(first.contains("not ready within 3 s"), "{first}");
    e.shutdown().await;
    for p in &all {
        println!(
            "{}: {:?}",
            p.want.block,
            super::engine::look(&p.socket, &p.want.container)
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
