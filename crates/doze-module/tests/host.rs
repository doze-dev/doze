//! The host crate against the real echo module: the pool, typed calls, the host's downloads, a client handed over and
//! spliced to a backend the host boots, notices, a module relaunched after it dies, and idle modules stopped.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]
mod host_support;

use doze_module_proto::msg::console::WireAccept;
use doze_module_proto::msg::instance::Toolchain;
use doze_module_proto::msg::run::{ResolveArgs, WithToolchain};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use host_support::*;

#[tokio::test(flavor = "current_thread")]
async fn typed_calls_downloads_and_notices_through_the_pool() {
    let notes = Arc::new(Mutex::new(Vec::new()));
    let p = pool(None, notes.clone(), Duration::from_secs(60));
    let m = p.get("echo").await.unwrap();
    assert_eq!(m.manifest.engine, "echo");
    let r = m
        .resolve(&ResolveArgs {
            instance: instance(),
            target: "t".into(),
            pins: vec![],
        })
        .await
        .unwrap();
    assert_eq!(r.toolchain.bin_dir, "/cache/2.4.1/bin");
    let tc = Toolchain {
        engine: "echo".into(),
        full: "2.4.1".into(),
        bin_dir: "/x".into(),
        tools: BTreeMap::new(),
    };
    m.plan(&WithToolchain {
        instance: instance(),
        toolchain: tc,
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        notes
            .lock()
            .unwrap()
            .contains(&"echo: planning the echo engine".to_string()),
        "{:?}",
        notes.lock().unwrap()
    );
    assert!(p.get("nope").await.is_err());
}

/// A client handed to the module, which reads its startup line, has the host boot the backend, and splices.
#[tokio::test(flavor = "current_thread")]
async fn a_client_is_handed_over_spliced_and_accounted() {
    let b = backend().await;
    let p = pool(Some(b.clone()), Arc::default(), Duration::from_secs(60));
    let m = p.get("echo").await.unwrap();
    let front = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    for i in 0..20 {
        let mut client = tokio::net::TcpStream::connect(front.local_addr().unwrap())
            .await
            .unwrap();
        let (accepted, _) = front.accept().unwrap();
        let req = WireAccept {
            instance: "e".into(),
            require_tls: false,
            local: true,
            tls: None,
        };
        let talk = async {
            client.write_all(b"STARTUP\n").await.unwrap();
            let mut ready = [0u8; 6];
            client.read_exact(&mut ready).await.unwrap();
            assert_eq!(&ready, b"READY\n");
            let token = format!("ping-{i}");
            client.write_all(token.as_bytes()).await.unwrap();
            let mut back = vec![0u8; token.len()];
            client.read_exact(&mut back).await.unwrap();
            assert_eq!(back, token.as_bytes());
            client.shutdown().await.unwrap();
        };
        let (r, ()) = tokio::join!(m.wire_accept(accepted, &req), talk);
        r.unwrap();
    }
    assert_eq!(b.boots.load(Ordering::SeqCst), 20);
    assert_eq!(
        b.in_use.load(Ordering::SeqCst),
        0,
        "acquire and release do not balance"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_dead_module_is_started_again_and_an_idle_one_stopped() {
    let p = pool(None, Arc::default(), Duration::from_millis(200));
    let first = p.get("echo").await.unwrap();
    first.shutdown(Duration::from_secs(2)).await;
    // The channel is seen closed once the process is gone; a loaded runner takes longer than a moment.
    for _ in 0..100 {
        if !first.is_alive() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!first.is_alive());
    let second = p.get("echo").await.unwrap();
    assert!(
        !Arc::ptr_eq(&first, &second) && second.is_alive(),
        "the dead module was not replaced"
    );
    second.network(&instance()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(p.reap_idle().await, vec!["echo".to_string()]);
    assert!(p.running().await.is_empty());
}

/// The D1 audit's idle fix: a module is never idle while a call is in flight (a download in `resolve` takes minutes),
/// and its idle time counts from the call's end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_module_is_not_idle_while_a_call_is_in_flight() {
    let p = Arc::new(pool(None, Arc::default(), Duration::from_millis(200)));
    let m = p.get("echo").await.unwrap();
    let call = {
        let m = m.clone();
        tokio::spawn(async move {
            m.resolve(&ResolveArgs {
                instance: instance(),
                target: "slow".into(),
                pins: vec![],
            })
            .await
        })
    };
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(m.idle_for(), Duration::ZERO, "a call is in flight");
    assert!(p.reap_idle().await.is_empty(), "longer than idle, but busy");
    call.await.unwrap().unwrap();
    assert!(
        m.idle_for() < Duration::from_millis(200),
        "counted from the end"
    );
    assert!(p.reap_idle().await.is_empty());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(p.reap_idle().await, vec!["echo".to_string()]);
}
