//! Another program takes the port an app was given, before the app listens there: it answers the app's readiness check, and
//! is never taken for the app.
#![allow(clippy::unwrap_used, clippy::panic)]
#![cfg(any(target_os = "macos", target_os = "linux"))]

mod common;

use common::*;
use doze_engine::{Cause, Engine, Probe, ProcessSpec};
use std::net::TcpListener;
use std::path::Path;
use std::time::Duration;

/// An app that listens 1.5 s after its start, being started; its port, once it was told.
async fn starting(
    d: &Dir,
    probe: Probe,
) -> (Engine, tokio::task::JoinHandle<Result<String, String>>, u16) {
    let file = d.file("port");
    let spec = listener(d, 1500)
        .ready(probe)
        .env("PORT_FILE", &file.to_string_lossy());
    let e = Engine::builder("t", d.path())
        .service(svc("alpha", spec))
        .build()
        .unwrap();
    let wake = tokio::spawn({
        let e = e.clone();
        async move {
            let woke = e.wake("alpha", Cause::Command).await;
            woke.map(|ep| ep.backend).map_err(|e| e.to_string())
        }
    });
    let told = || read(&file).is_some();
    assert!(eventually(Duration::from_secs(10), told).await);
    (e, wake, read(&file).unwrap())
}

fn read(file: &Path) -> Option<u16> {
    std::fs::read_to_string(file).ok()?.trim().parse().ok()
}

/// The helper under another name, listening at `port`: a program that is not this test's.
fn named(d: &Dir, name: &str, port: u16) -> std::process::Child {
    let at = d.file(name);
    std::fs::copy(HELPER, &at).unwrap();
    let mut c = std::process::Command::new(&at);
    c.args(["listen", "0"]).env("PORT", port.to_string());
    c.stdout(std::process::Stdio::null()).spawn().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn who_took_the_port_is_not_taken_for_the_app() {
    for (tag, probe) in [("tcp", Probe::Tcp), ("http", Probe::Http("/".into()))] {
        let d = Dir::new(&format!("stranger-{tag}"));
        let (e, wake, first) = starting(&d, probe).await;
        let mut other = named(&d, "other-app", first);
        let backend = wake.await.unwrap().unwrap();
        let second = read(&d.file("port")).unwrap();
        assert_ne!(first, second, "{tag}: on another port");
        assert_eq!(backend, format!("127.0.0.1:{second}"), "{tag}");
        assert_eq!(lines(&d.file("starts")), 2, "{tag}: started again once");
        let pid = pid_of(&e, "alpha");
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(pid_of(&e, "alpha"), pid, "{tag}: and it stays up");
        other.kill().unwrap();
        other.wait().unwrap();
        e.shutdown().await;
    }
}

/// One that is to have its own port is not started on another: who has it is said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn who_took_a_port_of_the_apps_own_is_named() {
    let d = Dir::new("stranger-direct");
    let port = doze_engine::ports::free_port().unwrap();
    let mut spec = ProcessSpec::new(run(&["listen", "1500"]), d.path()).port(port);
    spec.direct = true;
    spec.ready = Some(Probe::Tcp);
    let e = Engine::builder("t", d.path())
        .service(svc("alpha", spec))
        .build()
        .unwrap();
    let mut other = named(&d, "other-app", port);
    let why = e
        .wake("alpha", Cause::Command)
        .await
        .unwrap_err()
        .to_string();
    let said = format!(
        "alpha not ready: port {port}, which doze gave it, is taken by other-app (pid {})",
        other.id()
    );
    assert!(why.contains(&said), "{why}");
    other.kill().unwrap();
    other.wait().unwrap();
    e.shutdown().await;
}

/// Another doze that tries the port for itself has it for a moment.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_only_tried_the_port_is_waited_out() {
    let d = Dir::new("stranger-passing");
    let (e, wake, port) = starting(&d, Probe::Tcp).await;
    let held = TcpListener::bind(("127.0.0.1", port)).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(held);
    assert!(!wake.is_finished(), "the app does not listen yet");
    assert_eq!(wake.await.unwrap(), Ok(format!("127.0.0.1:{port}")));
    assert_eq!(lines(&d.file("starts")), 1);
    e.shutdown().await;
}

/// `docker run -p $PORT:80` as an app's run line: the port is Docker's own program's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_forwards_for_a_container_engine_is_the_app() {
    let d = Dir::new("stranger-forward");
    let (e, wake, port) = starting(&d, Probe::Tcp).await;
    let mut other = named(&d, "docker-proxy", port);
    let backend = tokio::time::timeout(Duration::from_millis(1200), wake).await;
    assert_eq!(backend.unwrap().unwrap(), Ok(format!("127.0.0.1:{port}")));
    other.kill().unwrap();
    other.wait().unwrap();
    e.shutdown().await;
}
