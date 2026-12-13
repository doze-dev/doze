//! Module health after ready, end to end with a real daemon (module protocol minor 6): the echo engine is started with
//! a health channel (its plan's `notify`), reports what it is told is wrong, and the daemon carries it in the
//! instance's `checks` (worst first), journals each raise and clear, and drops it when the instance stops. Nothing
//! else moves: the state stays what it was.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

mod daemon_support;

use daemon_support::*;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// One line to the instance's engine, on its backend; its echo back.
async fn tell(d: &doze_daemon::Daemon, line: &str) {
    let backend = d.engine().get("e").unwrap().backend;
    let line = format!("{line}\n");
    let mut got = String::new();
    match backend.strip_prefix("unix:") {
        #[cfg(unix)]
        Some(path) => {
            let mut s = BufReader::new(tokio::net::UnixStream::connect(path).await.unwrap());
            s.get_mut().write_all(line.as_bytes()).await.unwrap();
            s.read_line(&mut got).await.unwrap();
        }
        _ => {
            let mut s = BufReader::new(tokio::net::TcpStream::connect(&backend).await.unwrap());
            s.get_mut().write_all(line.as_bytes()).await.unwrap();
            s.read_line(&mut got).await.unwrap();
        }
    }
    assert_eq!(got, line);
}

/// `e` as `status` says it, once `pred` holds (each read waits at most the client's timeout; 100 tries).
async fn status_until(
    c: &std::sync::Arc<std::sync::Mutex<Raw>>,
    pred: impl Fn(&serde_json::Value) -> bool + Send + 'static,
) -> serde_json::Value {
    let c = c.clone();
    tokio::task::spawn_blocking(move || status_blocking(&mut c.lock().unwrap(), pred))
        .await
        .unwrap()
}

fn status_blocking(c: &mut Raw, pred: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    for _ in 0..100 {
        let st = c.ask(r#"{"id":7,"op":"status"}"#);
        let e = st["instances"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"] == "e")
            .cloned()
            .unwrap();
        if pred(&e) {
            return e;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    #[allow(clippy::panic)]
    {
        panic!("status never showed it");
    }
}

fn journal_health(d: &doze_daemon::Daemon) -> Vec<String> {
    let j = d.engine().journal().unwrap();
    doze_journal::read(j.path())
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == doze_journal::HEALTH && e.instance == "e")
        .map(|e| e.detail)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_condition_reaches_status_and_the_journal_and_goes_with_the_process() {
    let (dir, _port) = project("health");
    let Some((d, _s, sock, _front)) = serve(&dir).await else {
        return;
    };
    d.engine()
        .wake("e", doze_engine::Cause::Command)
        .await
        .unwrap();
    let c = tokio::task::spawn_blocking(move || Raw::open(&sock))
        .await
        .unwrap();
    let c = std::sync::Arc::new(std::sync::Mutex::new(c));
    let st = status_until(&c, |_| true).await;
    assert!(st.get("checks").is_none(), "nothing wrong at first: {st}");
    let state = st["state"].clone();

    tell(&d, "health warn data_large data passed 20 GB").await;
    tell(&d, "health bad disk_full the disk is full").await;
    let e = status_until(&c, |e| e["checks"].as_array().is_some_and(|a| a.len() == 2)).await;
    assert_eq!(
        e["checks"],
        serde_json::json!([
            {"id":"disk_full","name":"the disk is full","status":"bad","restart":true},
            {"id":"data_large","name":"data passed 20 GB","status":"warn"}
        ]),
        "worst first: {e}"
    );
    assert_eq!(e["state"], state, "health is not a state");

    tell(&d, "health clear disk_full").await;
    let e = status_until(&c, |e| e["checks"].as_array().is_some_and(|a| a.len() == 1)).await;
    assert_eq!(e["checks"][0]["id"], "data_large");
    assert_eq!(
        journal_health(&d),
        [
            "bad: the disk is full",
            "warn: data passed 20 GB",
            "cleared: the disk is full"
        ]
    );

    d.engine()
        .stop("e", doze_engine::Cause::Command)
        .await
        .unwrap();
    let e = status_until(&c, |e| e["state"] == "reaped").await;
    assert!(e.get("checks").is_none(), "gone with the process: {e}");
    assert_eq!(
        journal_health(&d).len(),
        3,
        "a stop journals no clear of its own"
    );
}
