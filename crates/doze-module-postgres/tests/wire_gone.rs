//! Counted sessions through the wire filter, on the real server behind its unix socket, end however the session ends:
//! the client killed, half-closed, closed or reset, or the module gone mid-splice (the shop stack's db, 2026-11-30,
//! held awake by four sessions that were gone).
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

mod wire_front;

use doze_module_host::Running;
use doze_module_proto::msg::error::Error;
use doze_module_proto::msg::instance::Address;
use doze_module_test::Booted;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use wire_front::*;

/// A query on the server's own socket (not through the filter).
fn on_socket(b: &Booted, q: &str) -> Result<String, String> {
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
    let mut c = std::process::Command::new(std::path::Path::new(&b.toolchain.bin_dir).join("psql"));
    c.args([
        "-X", "-tA", "-h", &dir, "-p", &port, "-U", "postgres", "-d", "wire", "-c", q,
    ]);
    run(c)
}

/// Client sessions on the server besides the one asking.
fn sessions(b: &Booted) -> String {
    on_socket(
        b,
        "SELECT count(*) FROM pg_stat_activity WHERE backend_type = 'client backend' AND pid <> pg_backend_pid()",
    )
    .unwrap()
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

/// `n` drivers' sessions through `m`, each past its startup: the clients, and their hand-offs' calls.
async fn drivers(
    m: &Arc<Running>,
    n: usize,
) -> Vec<(
    tokio::net::TcpStream,
    tokio::task::JoinHandle<Result<(), Error>>,
)> {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut open = Vec::new();
    for _ in 0..n {
        let mut s = tokio::net::TcpStream::connect(l.local_addr().unwrap())
            .await
            .unwrap();
        let (c, _) = l.accept().await.unwrap();
        let c = c.into_std().unwrap();
        let call = {
            let m = m.clone();
            tokio::spawn(async move { m.wire_accept(c, &plain()).await })
        };
        send_startup(&mut s, 0).await;
        until_ready(&mut s).await;
        open.push((s, call));
    }
    open
}

/// The shop stack's db (2026-11-30), on the real server behind its unix socket: four sessions spliced, then the module
/// gone mid-splice (the pool had stopped it as idle). The sessions end on the server, and nothing stays counted. Each
/// twice, with a module process of its own.
#[tokio::test(flavor = "multi_thread")]
async fn sessions_of_a_module_gone_mid_splice_are_not_left_counted() {
    let Some(h) = harness() else { return };
    let f = front(&h, plain).await;
    for round in 0..2 {
        let m: Arc<Running> = Arc::new(h.module_with(Some(f.boots.clone())).await.unwrap());
        let open = drivers(&m, 4).await;
        assert_eq!(settles(&f.boots.in_use, 4).await, 4, "round {round}");
        assert_eq!(sessions(&f.booted), "4", "round {round}");
        m.shutdown(Duration::from_millis(200)).await;
        for (_s, call) in open {
            let r = tokio::time::timeout(Duration::from_secs(10), call)
                .await
                .unwrap()
                .unwrap();
            assert!(r.is_err(), "round {round}: the module is gone mid-splice");
        }
        assert_eq!(
            settles(&f.boots.in_use, 0).await,
            0,
            "round {round}: a module gone mid-splice left its sessions counted"
        );
        assert!(no_sessions(&f.booted).await, "round {round}: sessions left");
    }
    f.booted.stop(Duration::from_secs(20)).await;
}

/// A psql killed (SIGKILL) mid-query, and drivers that half-close, close, or are reset: every count comes back, each
/// path twice. A killed client's session lasts until its query ends, as on PostgreSQL itself (it reads its socket, and
/// sees the client gone, only between queries): the server is still working for it, so it stays counted till then.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_killed_half_closed_or_reset_is_not_left_counted() {
    let Some(h) = harness() else { return };
    let f = front(&h, plain).await;
    for round in 0..2 {
        let mut c = psql(&f, "disable", "SELECT pg_sleep(3)");
        c.stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let mut child = c.spawn().unwrap();
        wait_for_sleep(&f.booted).await;
        assert_eq!(f.boots.in_use.load(Ordering::SeqCst), 1, "round {round}");
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(
            f.boots.in_use.load(Ordering::SeqCst),
            1,
            "round {round}: its query still runs"
        );
        assert_eq!(
            settles(&f.boots.in_use, 0).await,
            0,
            "round {round}: a killed psql stayed counted"
        );
        for how in ["half-close", "close", "reset"] {
            let mut open = drivers(&f.module, 4).await;
            assert_eq!(settles(&f.boots.in_use, 4).await, 4, "{how}, round {round}");
            for (s, _) in &mut open {
                match how {
                    "half-close" => s.shutdown().await.unwrap(),
                    "reset" => s.set_zero_linger().unwrap(),
                    _ => {}
                }
            }
            if how == "half-close" {
                for (s, _) in &mut open {
                    let mut rest = Vec::new();
                    let _ = s.read_to_end(&mut rest).await;
                }
            }
            for (s, call) in open {
                drop(s);
                let _ = tokio::time::timeout(Duration::from_secs(10), call)
                    .await
                    .unwrap()
                    .unwrap();
            }
            assert_eq!(
                settles(&f.boots.in_use, 0).await,
                0,
                "{how}, round {round}: sessions stayed counted"
            );
            assert!(no_sessions(&f.booted).await, "{how}, round {round}");
        }
    }
    f.booted.stop(Duration::from_secs(20)).await;
}

/// Waits (up to five seconds) for the server to have no client sessions.
async fn no_sessions(b: &Booted) -> bool {
    for _ in 0..100 {
        if sessions(b) == "0" {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}
