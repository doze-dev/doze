//! A hand-off's counts against the real echo module: given back however the hand-off ends (the module gone mid-splice,
//! the client closed, half-closed, reset, or gone mid-wake, its instance removed), and the module busy while it has a
//! client.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod host_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use host_support::*;

/// The shop stack's db (2026-11-30): the module was stopped while it was splicing four clients, so their releases
/// never came and the instance was held awake for ever. The host owns the counts now: they end with the hand-off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_module_gone_mid_splice_leaves_nothing_counted() {
    let b = backend().await;
    let p = pool(Some(b.clone()), Arc::default(), Duration::from_secs(60));
    let front = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    // Twice: a second module process after the first is gone counts from nothing, too.
    for _ in 0..2 {
        let m = p.get("echo").await.unwrap();
        let mut open = Vec::new();
        for _ in 0..4 {
            open.push(spliced(&m, &front).await);
        }
        assert_eq!(settles(&b.in_use, 4).await, 4);
        m.shutdown(Duration::from_millis(200)).await;
        for (_client, call) in open {
            let r = tokio::time::timeout(Duration::from_secs(10), call)
                .await
                .unwrap()
                .unwrap();
            assert!(r.is_err(), "the module is gone mid-splice");
        }
        assert_eq!(
            settles(&b.in_use, 0).await,
            0,
            "a module gone mid-splice left its connections counted"
        );
    }
}

/// The cause of the leak: the pool stopped the module as idle while it was splicing clients (a hand-off was not a call
/// in flight). A module is busy while it has a client.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_module_is_not_stopped_as_idle_while_it_has_a_client() {
    let b = backend().await;
    let p = pool(Some(b.clone()), Arc::default(), Duration::from_millis(200));
    let m = p.get("echo").await.unwrap();
    let front = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let (mut client, call) = spliced(&m, &front).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(m.idle_for(), Duration::ZERO, "a client is handed over");
    assert!(p.reap_idle().await.is_empty(), "longer than idle, but busy");
    client.write_all(b"still").await.unwrap();
    let mut back = [0u8; 5];
    client.read_exact(&mut back).await.unwrap();
    assert_eq!(&back, b"still");
    drop(client);
    call.await.unwrap().unwrap();
    assert_eq!(b.in_use.load(Ordering::SeqCst), 0);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(p.reap_idle().await, vec!["echo".to_string()]);
}

/// A client that closes, half-closes (and reads on until the backend is done), or is reset gives its count back,
/// each path twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_closed_half_closed_or_reset_gives_its_count_back() {
    let b = backend().await;
    let p = pool(Some(b.clone()), Arc::default(), Duration::from_secs(60));
    let m = p.get("echo").await.unwrap();
    let front = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    for round in 0..2 {
        for how in ["close", "half-close", "reset"] {
            let (mut client, call) = spliced(&m, &front).await;
            assert_eq!(settles(&b.in_use, 1).await, 1, "{how}, round {round}");
            match how {
                "close" => drop(client),
                "half-close" => {
                    client.write_all(b"last").await.unwrap();
                    client.shutdown().await.unwrap();
                    let mut rest = Vec::new();
                    client.read_to_end(&mut rest).await.unwrap();
                    assert_eq!(rest, b"last", "its last answers still reach it");
                }
                _ => {
                    client.set_zero_linger().unwrap();
                    drop(client);
                }
            }
            let r = tokio::time::timeout(Duration::from_secs(10), call)
                .await
                .unwrap()
                .unwrap();
            assert!(how == "reset" || r.is_ok(), "{how}: {r:?}");
            assert_eq!(
                settles(&b.in_use, 0).await,
                0,
                "{how}, round {round}: the count leaked"
            );
        }
    }
}

/// A client gone while its backend wakes is never left counted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_gone_mid_wake_is_not_left_counted() {
    let b = backend().await;
    b.boot_ms.store(500, Ordering::SeqCst);
    let p = pool(Some(b.clone()), Arc::default(), Duration::from_secs(60));
    let m = p.get("echo").await.unwrap();
    let front = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    for _ in 0..2 {
        let mut client = tokio::net::TcpStream::connect(front.local_addr().unwrap())
            .await
            .unwrap();
        let (accepted, _) = front.accept().unwrap();
        let call = {
            let m = m.clone();
            tokio::spawn(async move { m.wire_accept(accepted, &plain()).await })
        };
        client.write_all(b"STARTUP\n").await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(client);
        let _ = tokio::time::timeout(Duration::from_secs(10), call)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(settles(&b.in_use, 0).await, 0);
    }
}

/// An instance removed while a client is connected (the host counts nothing for it): when the client leaves, the
/// module's release pairs with its uncounted acquire, so the hand-off ends well (the daemon logs no failure), twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_of_a_removed_instance_ends_without_a_failure() {
    let b = backend().await;
    b.gone.store(true, Ordering::SeqCst);
    let p = pool(Some(b.clone()), Arc::default(), Duration::from_secs(60));
    let m = p.get("echo").await.unwrap();
    let front = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    for _ in 0..2 {
        let (client, call) = spliced(&m, &front).await;
        drop(client);
        let r = tokio::time::timeout(Duration::from_secs(10), call)
            .await
            .unwrap()
            .unwrap();
        assert!(r.is_ok(), "the hand-off failed: {r:?}");
        assert_eq!(b.in_use.load(Ordering::SeqCst), 0);
    }
}
