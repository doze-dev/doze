//! The host crate against the real echo module: the pool, typed calls, the host's downloads, a client handed over and
//! spliced to a backend the host boots, notices, a module relaunched after it dies, and idle modules stopped.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use doze_module_host::{Backends, BoxFuture, Downloads, Held, Notice, Pool, Services};
use doze_module_proto::msg::console::WireAccept;
use doze_module_proto::msg::error::Error;
use doze_module_proto::msg::instance::{Address, Instance, Toolchain};
use doze_module_proto::msg::run::{Ensure, Ensured, ResolveArgs, WithToolchain};
use doze_module_proto::msg::value::{Node, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

struct Mirror;
impl Downloads for Mirror {
    fn resolve_major<'a>(
        &'a self,
        _e: &'a str,
        _m: &'a str,
    ) -> BoxFuture<'a, Result<String, Error>> {
        Box::pin(async { Ok("2.4.1".to_string()) })
    }
    fn ensure<'a>(&'a self, r: &'a Ensure) -> BoxFuture<'a, Result<Ensured, Error>> {
        Box::pin(async move {
            // A download that takes a while, for the idle test.
            if r.target == "slow" {
                tokio::time::sleep(Duration::from_millis(700)).await;
            }
            Ok(Ensured {
                bin_dir: format!("/cache/{}/bin", r.full),
                digest: "sha256:abc".into(),
            })
        })
    }
}

/// A backend that answers READY to a startup line and echoes the rest; counts boots and in-use connections. A boot
/// takes `boot_ms` (a slow wake).
struct Backend {
    addr: String,
    boots: AtomicU32,
    in_use: Arc<AtomicI64>,
    boot_ms: AtomicU64,
}
/// One in-use connection, given back when dropped.
struct InUse(Arc<AtomicI64>);
impl Drop for InUse {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
impl Backends for Backend {
    fn boot<'a>(&'a self, _i: &'a str) -> BoxFuture<'a, Result<Address, Error>> {
        self.boots.fetch_add(1, Ordering::SeqCst);
        let wait = Duration::from_millis(self.boot_ms.load(Ordering::SeqCst));
        Box::pin(async move {
            tokio::time::sleep(wait).await;
            Ok(Address::Tcp(self.addr.clone()))
        })
    }
    fn acquire(&self, _i: &str) -> Option<Held> {
        self.in_use.fetch_add(1, Ordering::SeqCst);
        Some(Box::new(InUse(self.in_use.clone())))
    }
}

async fn backend() -> Arc<Backend> {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            tokio::spawn(async move {
                let mut s = BufReader::new(s);
                let mut line = String::new();
                if s.read_line(&mut line).await.is_ok() && line.starts_with("STARTUP") {
                    let mut s = s.into_inner();
                    let _ = s.write_all(b"READY\n").await;
                    let (mut r, mut w) = s.split();
                    let _ = tokio::io::copy(&mut r, &mut w).await;
                }
            });
        }
    });
    Arc::new(Backend {
        addr,
        boots: AtomicU32::new(0),
        in_use: Arc::default(),
        boot_ms: AtomicU64::new(0),
    })
}

fn pool(b: Option<Arc<Backend>>, notices: Arc<Mutex<Vec<String>>>, idle: Duration) -> Pool {
    let sink: doze_module_host::Notices = Arc::new(move |engine, n| {
        if let Notice::Log(r) = n {
            notices
                .lock()
                .unwrap()
                .push(format!("{engine}: {}", r.message));
        }
    });
    let services = Services {
        downloads: Arc::new(Mirror),
        backends: b.map(|b| b as Arc<dyn Backends>),
        notices: Some(sink),
    };
    let locate: doze_module_host::Locate =
        Arc::new(|e| (e == "echo").then(|| env!("CARGO_BIN_EXE_doze-module-echo").into()));
    Pool::new(services, locate, idle)
}

fn instance() -> Instance {
    Instance {
        name: "e".into(),
        engine: "echo".into(),
        version: "2".into(),
        data_dir: String::new(),
        socket_dir: "/run/e".into(),
        spec: Node::bare(Value::Map(BTreeMap::new())),
        host: String::new(),
        listeners: BTreeMap::new(),
        deps: vec![],
        toolchain: None,
        dir: String::new(),
    }
}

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

fn plain() -> WireAccept {
    WireAccept {
        instance: "e".into(),
        require_tls: false,
        local: true,
        tls: None,
    }
}

/// A client handed to `m` through `front`, past its startup: the client, and the hand-off's call.
async fn spliced(
    m: &Arc<doze_module_host::Running>,
    front: &std::net::TcpListener,
) -> (
    tokio::net::TcpStream,
    tokio::task::JoinHandle<Result<(), Error>>,
) {
    let mut client = tokio::net::TcpStream::connect(front.local_addr().unwrap())
        .await
        .unwrap();
    let (accepted, _) = front.accept().unwrap();
    let call = {
        let m = m.clone();
        tokio::spawn(async move { m.wire_accept(accepted, &plain()).await })
    };
    client.write_all(b"STARTUP\n").await.unwrap();
    let mut ready = [0u8; 6];
    client.read_exact(&mut ready).await.unwrap();
    assert_eq!(&ready, b"READY\n");
    (client, call)
}

/// Waits (up to ten seconds) for `count` to come to `want`.
async fn settles(count: &AtomicI64, want: i64) -> i64 {
    for _ in 0..200 {
        if count.load(Ordering::SeqCst) == want {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    count.load(Ordering::SeqCst)
}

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
        assert_eq!(b.in_use.load(Ordering::SeqCst), 4);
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
            assert_eq!(b.in_use.load(Ordering::SeqCst), 1, "{how}, round {round}");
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
