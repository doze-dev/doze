//! What the wire-filter tests share: the real build, a host whose spliced sessions are counted, a front door that
//! hands each connection to the module, psql and a hand-written driver.
#![allow(dead_code)]

use doze_module_host::{Backends, BoxFuture, Held, Running};
use doze_module_proto::msg::console::WireAccept;
use doze_module_proto::msg::error::Error;
use doze_module_proto::msg::instance::Address;
use doze_module_test::{Booted, Harness, acceptance};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(crate) fn harness() -> Option<Harness> {
    acceptance(env!("CARGO_BIN_EXE_doze-module-postgres"), "postgres").unwrap()
}

pub(crate) fn major(h: &Harness) -> u32 {
    let out = std::process::Command::new(h.bin_dir.join("postgres"))
        .arg("--version")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    text.split_whitespace()
        .last()
        .unwrap()
        .split('.')
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

/// The host's side: the instance is booted already; spliced sessions are counted.
pub(crate) struct Boots {
    pub(crate) addr: Address,
    pub(crate) in_use: Arc<AtomicI64>,
    /// The most sessions spliced at once: a filter that never acquired would leave `in_use` at 0 too.
    pub(crate) peak: AtomicI64,
}

impl Backends for Boots {
    fn boot<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<Address, Error>> {
        Box::pin(async move { Ok(self.addr.clone()) })
    }
    fn acquire(&self, _: &str) -> Option<Held> {
        let now = self.in_use.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        Some(Box::new(InUse(self.in_use.clone())))
    }
}

/// One spliced session, given back when dropped.
pub(crate) struct InUse(Arc<AtomicI64>);
impl Drop for InUse {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A booted instance with a front door: a loopback port whose connections are handed to the module.
pub(crate) struct Front {
    pub(crate) booted: Booted,
    pub(crate) boots: Arc<Boots>,
    pub(crate) port: u16,
    /// The module the connections are handed to.
    pub(crate) module: Arc<Running>,
}

/// `req` is asked for each connection, as the daemon builds a `wire.accept` per connection.
pub(crate) async fn front(
    h: &Harness,
    req: impl Fn() -> WireAccept + Send + Sync + 'static,
) -> Front {
    let booted = h
        .boot(&format!(
            "postgres \"wire\" {{\n  version = {}\n}}\n",
            major(h)
        ))
        .await
        .unwrap();
    let boots = Arc::new(Boots {
        addr: booted.backend().unwrap(),
        in_use: Arc::default(),
        peak: AtomicI64::new(0),
    });
    let m: Arc<Running> = Arc::new(h.module_with(Some(boots.clone())).await.unwrap());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let module = m.clone();
    tokio::spawn(async move {
        while let Ok((c, _)) = l.accept().await {
            let (m, req) = (m.clone(), req());
            let c = c.into_std().unwrap();
            tokio::spawn(async move { m.wire_accept(c, &req).await });
        }
    });
    Front {
        booted,
        boots,
        port,
        module,
    }
}

pub(crate) fn plain() -> WireAccept {
    WireAccept {
        instance: "wire".into(),
        require_tls: false,
        local: true,
        tls: None,
    }
}

pub(crate) fn psql(f: &Front, sslmode: &str, q: &str) -> std::process::Command {
    let mut c =
        std::process::Command::new(std::path::Path::new(&f.booted.toolchain.bin_dir).join("psql"));
    let conn = format!(
        "host=127.0.0.1 port={} user=postgres dbname=wire sslmode={sslmode}",
        f.port
    );
    c.args(["-X", "-tA", &conn, "-c", q]);
    c
}

pub(crate) fn run(mut c: std::process::Command) -> Result<String, String> {
    let out = c.output().unwrap();
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Polls the server (on its socket) until a pg_sleep query runs.
pub(crate) async fn wait_for_sleep(b: &Booted) {
    let Some(Address::Unix(sock)) = b.backend() else {
        panic!()
    };
    let p = std::path::Path::new(&sock);
    let dir = p.parent().unwrap().to_string_lossy().to_string();
    let port = p
        .file_name()
        .unwrap()
        .to_string_lossy()
        .trim_start_matches(".s.PGSQL.")
        .to_string();
    let q = "SELECT count(*) FROM pg_stat_activity WHERE query LIKE 'SELECT pg_sleep%' AND state = 'active'";
    for _ in 0..100 {
        let mut c =
            std::process::Command::new(std::path::Path::new(&b.toolchain.bin_dir).join("psql"));
        c.args([
            "-X", "-tA", "-h", &dir, "-p", &port, "-U", "postgres", "-d", "wire", "-c", q,
        ]);
        if run(c).as_deref() == Ok("1") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the query never ran");
}

/// A hand-written driver's messages.
pub(crate) async fn send_startup(s: &mut tokio::net::TcpStream, minor: u32) {
    let mut body = (3u32 << 16 | minor).to_be_bytes().to_vec();
    body.extend(b"user\0postgres\0database\0wire\0\0");
    let len = u32::try_from(body.len() + 4).unwrap();
    s.write_all(&len.to_be_bytes()).await.unwrap();
    s.write_all(&body).await.unwrap();
}

/// Messages until ReadyForQuery: (type, payload) each.
pub(crate) async fn until_ready(s: &mut tokio::net::TcpStream) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    loop {
        let mut h = [0u8; 5];
        s.read_exact(&mut h).await.unwrap();
        let len = u32::from_be_bytes([h[1], h[2], h[3], h[4]]) as usize - 4;
        let mut p = vec![0u8; len];
        s.read_exact(&mut p).await.unwrap();
        out.push((h[0], p));
        if h[0] == b'Z' {
            return out;
        }
    }
}
