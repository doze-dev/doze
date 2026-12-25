//! The front door with more connections than it has places for: nobody is turned away for good, a WebSocket stays, and
//! one that says nothing gives its place up.
#![allow(clippy::unwrap_used)]

use super::{FrontConfig, serve};
use crate::room::Waits;
use crate::{Name, Registry};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

const SOON: Duration = Duration::from_secs(10);

/// A backend that echoes after an upgrade, and else answers `ok` and keeps the connection.
async fn backend() -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let asked =
                    String::from_utf8_lossy(buf.get(..n).unwrap_or_default()).to_lowercase();
                if asked.contains("upgrade: websocket") {
                    let _ = s.write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n").await;
                    let (mut r, mut w) = s.split();
                    let _ = tokio::io::copy(&mut r, &mut w).await;
                } else {
                    let _ = s
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                        .await;
                }
            });
        }
    });
    at
}

/// A front door with `places` for `web.shop.doze`, and its two addresses.
async fn door(places: usize, waits: Waits) -> (super::FrontDoor, String, String) {
    let home = crate::registry::tests::home();
    let reg = Registry::open(&home, "t");
    let web = reg.claim(&Name::qualified("web", "shop")).unwrap();
    web.route(&backend().await.to_string()).unwrap();
    let mut cfg = FrontConfig::for_netd(&reg, &home.join("ca"), std::net::Ipv4Addr::LOCALHOST);
    (cfg.places, cfg.waits) = (places, waits);
    let mut door = serve(cfg);
    assert!(door.bound(SOON).await);
    let at = |key: &str| reg.snapshot().get(key).map(|e| e.target.clone());
    let both = timeout(SOON, async {
        loop {
            if let (Some(a), Some(b)) = (
                at(crate::front::INGRESS_NETD_KEY),
                at(crate::front::INGRESS_NETD_TLS_KEY),
            ) {
                return (a, b);
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    let (plain, tls) = both.await.unwrap();
    (door, plain, tls)
}

fn quick() -> Waits {
    Waits {
        fresh: Duration::from_millis(100),
        ..Waits::default()
    }
}

async fn ask(s: &mut TcpStream, extra: &str) -> String {
    let req = format!("GET / HTTP/1.1\r\nHost: web.shop.doze\r\n{extra}\r\n");
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = vec![0u8; 4096];
    let n = timeout(SOON, s.read(&mut buf)).await.unwrap().unwrap();
    String::from_utf8_lossy(buf.get(..n).unwrap()).into_owned()
}

/// Whether the other end closes `s`.
async fn closed(s: &mut TcpStream) -> bool {
    timeout(SOON, s.read(&mut [0u8; 64]))
        .await
        .is_ok_and(|r| matches!(r, Ok(0) | Err(_)))
}

#[tokio::test]
async fn a_crowd_waits_for_a_place_and_a_websocket_keeps_its_own() {
    let (door, plain, _) = door(4, quick()).await;
    let mut socket = TcpStream::connect(&plain).await.unwrap();
    let up = ask(&mut socket, "Connection: Upgrade\r\nUpgrade: websocket\r\n").await;
    assert!(up.starts_with("HTTP/1.1 101"), "{up}");
    // One that asked once and is kept, and many that never say a word: all but the WebSocket's places are theirs.
    let mut kept = TcpStream::connect(&plain).await.unwrap();
    assert!(ask(&mut kept, "").await.ends_with("ok"));
    let mut silent = Vec::new();
    for _ in 0..12 {
        silent.push(TcpStream::connect(&plain).await.unwrap());
    }
    // Everybody who asks is answered, more of them than there are places.
    let mut asking = Vec::new();
    for _ in 0..12 {
        let at = plain.clone();
        asking.push(tokio::spawn(async move {
            let mut s = TcpStream::connect(at).await.unwrap();
            ask(&mut s, "Connection: close\r\n").await
        }));
    }
    for a in asking {
        let said = a.await.unwrap();
        assert!(said.ends_with("ok"), "{said}");
    }
    assert!(closed(&mut kept).await, "the idle one made room");
    socket.write_all(b"ping").await.unwrap();
    let mut echo = [0u8; 4];
    timeout(SOON, socket.read_exact(&mut echo))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&echo, b"ping", "the open one went on");
    drop(silent);
    door.close().await;
}

#[tokio::test]
async fn one_that_says_nothing_is_let_go() {
    let waits = Waits {
        headers: Duration::from_millis(200),
        handshake: Duration::from_millis(200),
        ..Waits::default()
    };
    let (door, plain, tls) = door(16, waits).await;
    let mut half = TcpStream::connect(&plain).await.unwrap();
    half.write_all(b"GET / HTTP/1.1\r\nHost: web")
        .await
        .unwrap();
    let mut silent = TcpStream::connect(&plain).await.unwrap();
    let mut no_hello = TcpStream::connect(&tls).await.unwrap();
    for (s, what) in [
        (&mut half, "half a request"),
        (&mut silent, "no request"),
        (&mut no_hello, "no hello"),
    ] {
        assert!(closed(s).await, "{what}");
    }
    // A WebSocket that is quiet for longer than that is not one of them.
    let mut socket = TcpStream::connect(&plain).await.unwrap();
    ask(&mut socket, "Connection: Upgrade\r\nUpgrade: websocket\r\n").await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    socket.write_all(b"ping").await.unwrap();
    let mut echo = [0u8; 4];
    timeout(SOON, socket.read_exact(&mut echo))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&echo, b"ping");
    door.close().await;
}
