//! What the host tests share: the echo module in a pool, a mirror for its downloads, and a backend whose boots and
//! in-use connections are counted, with a client handed over past its startup.
#![allow(dead_code)]

use doze_module_host::{Backends, BoxFuture, Downloads, Held, Notice, Pool, Services};
use doze_module_proto::msg::console::WireAccept;
use doze_module_proto::msg::error::Error;
use doze_module_proto::msg::instance::{Address, Instance};
use doze_module_proto::msg::run::{Ensure, Ensured};
use doze_module_proto::msg::value::{Node, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

pub(crate) struct Mirror;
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
pub(crate) struct Backend {
    pub(crate) addr: String,
    pub(crate) boots: AtomicU32,
    pub(crate) in_use: Arc<AtomicI64>,
    pub(crate) boot_ms: AtomicU64,
    /// The instance is no longer declared: a connection is not counted.
    pub(crate) gone: AtomicBool,
}
/// One in-use connection, given back when dropped.
pub(crate) struct InUse(Arc<AtomicI64>);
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
        if self.gone.load(Ordering::SeqCst) {
            return None;
        }
        self.in_use.fetch_add(1, Ordering::SeqCst);
        Some(Box::new(InUse(self.in_use.clone())))
    }
}

pub(crate) async fn backend() -> Arc<Backend> {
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
        gone: AtomicBool::new(false),
    })
}

pub(crate) fn pool(
    b: Option<Arc<Backend>>,
    notices: Arc<Mutex<Vec<String>>>,
    idle: Duration,
) -> Pool {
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

pub(crate) fn instance() -> Instance {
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
        containers: None,
    }
}

pub(crate) fn plain() -> WireAccept {
    WireAccept {
        instance: "e".into(),
        require_tls: false,
        local: true,
        tls: None,
    }
}

/// A client handed to `m` through `front`, past its startup: the client, and the hand-off's call.
pub(crate) async fn spliced(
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
pub(crate) async fn settles(count: &AtomicI64, want: i64) -> i64 {
    for _ in 0..200 {
        if count.load(Ordering::SeqCst) == want {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    count.load(Ordering::SeqCst)
}
