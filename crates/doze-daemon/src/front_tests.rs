//! The front's own splice (an instance doze fronts that takes no hand-off): each connection counted once while it
//! lasts, against a TCP backend and a unix-socket one, however the client ends. The control for the hand-off's counts
//! (doze-module-host's `hands`), which were what leaked.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::splice;
use doze_engine::{Engine, ProcessSpec, Service};
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("dzf-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// An engine declaring `db` (never started: a hold counts against a declaration).
fn engine(dir: &std::path::Path) -> Engine {
    Engine::builder("t", dir)
        .service(Service::process("db", ProcessSpec::new(["true"], dir)))
        .build()
        .unwrap()
}

fn conns(e: &Engine) -> u32 {
    e.get("db").unwrap().conns
}

async fn settles(e: &Engine, want: u32) -> u32 {
    for _ in 0..200 {
        if conns(e) == want {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    conns(e)
}

/// Echoes each connection until its client is done, then closes.
async fn echo<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static>(s: S) {
    let (mut r, mut w) = tokio::io::split(s);
    let _ = tokio::io::copy(&mut r, &mut w).await;
}

/// A client that got an answer through doze is what finishes a first start; one that found nobody is not.
#[tokio::test]
async fn the_first_answer_to_a_client_is_told() {
    let dir = std::env::temp_dir().join(format!("dzd-front-answered-{}", std::process::id()));
    let e = Engine::builder("t", &dir).build().unwrap();
    let front = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let program = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let backend = program.local_addr().unwrap().to_string();
    for answers in [false, true] {
        let mut c = TcpStream::connect(front.local_addr().unwrap())
            .await
            .unwrap();
        let (mut conn, _) = front.accept().await.unwrap();
        let (told, mut heard) = tokio::sync::mpsc::unbounded_channel();
        let then: Box<dyn FnOnce() + Send> = Box::new(move || told.send(()).unwrap());
        let serves = async {
            let (s, _) = program.accept().await.unwrap();
            if answers {
                echo(s).await;
            }
        };
        let client = async {
            let _ = c.write_all(b"hi").await;
            let _ = c.shutdown().await;
            let _ = c.read_to_end(&mut Vec::new()).await;
        };
        // The connection ends with it, as in the front.
        let e = &e;
        let backend = &backend;
        let carried = async move {
            splice(e, "db", (&mut conn, Some(then)), backend, Duration::ZERO).await;
        };
        tokio::join!(carried, serves, client);
        assert_eq!(heard.recv().await.is_some(), answers);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The ways a client ends, each run twice with four connections open: the count comes back to 0 every time.
async fn every_end(e: &Engine, backend: &str) {
    let front = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = front.local_addr().unwrap();
    for round in 0..2 {
        for how in ["close", "half-close", "reset"] {
            let mut clients = Vec::new();
            let mut splices = Vec::new();
            for _ in 0..4 {
                let mut c = TcpStream::connect(at).await.unwrap();
                let (mut conn, _) = front.accept().await.unwrap();
                let (e, backend) = (e.clone(), backend.to_string());
                splices.push(tokio::spawn(async move {
                    splice(&e, "db", (&mut conn, None), &backend, Duration::ZERO).await;
                }));
                c.write_all(b"hi").await.unwrap();
                let mut back = [0u8; 2];
                c.read_exact(&mut back).await.unwrap();
                clients.push(c);
            }
            assert_eq!(settles(e, 4).await, 4, "{how}, round {round}");
            for mut c in clients {
                match how {
                    "half-close" => {
                        c.shutdown().await.unwrap();
                        let mut rest = Vec::new();
                        c.read_to_end(&mut rest).await.unwrap();
                    }
                    "reset" => c.set_zero_linger().unwrap(),
                    _ => {}
                }
                drop(c);
            }
            for s in splices {
                tokio::time::timeout(Duration::from_secs(10), s)
                    .await
                    .unwrap()
                    .unwrap();
            }
            assert_eq!(conns(e), 0, "{how}, round {round}: the count leaked");
        }
    }
}

/// A client whose instance could not be woken had already said something: it reads an end, not a reset, whatever it
/// said and however long it stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_nothing_serves_reads_an_end_and_not_a_reset() {
    let front = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = front.local_addr().unwrap();
    for said in [0, 8, 100_000] {
        let mut c = TcpStream::connect(at).await.unwrap();
        c.write_all(&vec![7; said]).await.unwrap();
        let (conn, _) = front.accept().await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let hung = tokio::spawn(super::hang_up(conn));
        let mut rest = Vec::new();
        let read = tokio::time::timeout(Duration::from_secs(5), c.read_to_end(&mut rest));
        assert_eq!(read.await.unwrap().unwrap(), 0, "after {said} bytes");
        // One that never closes does not hold it for good.
        tokio::time::timeout(Duration::from_secs(5), hung)
            .await
            .unwrap()
            .unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tcp_backend_s_connections_are_given_back_however_they_end() {
    let dir = temp("tcp");
    let e = engine(&dir);
    let b = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let backend = b.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        while let Ok((s, _)) = b.accept().await {
            tokio::spawn(echo(s));
        }
    });
    every_end(&e, &backend).await;
    e.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_unix_socket_backend_s_connections_are_given_back_however_they_end() {
    let dir = temp("unix");
    let e = engine(&dir);
    let sock = dir.join("b.sock");
    let b = tokio::net::UnixListener::bind(&sock).unwrap();
    tokio::spawn(async move {
        while let Ok((s, _)) = b.accept().await {
            tokio::spawn(echo(s));
        }
    });
    every_end(&e, &format!("unix:{}", sock.display())).await;
    e.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}

/// Who cannot be had at a port is named by the address that somebody has: 127.0.0.1, or the `::1` beside it.
#[tokio::test]
async fn a_port_taken_at_one_loopback_is_said_of_that_one() {
    use std::net::{SocketAddr, TcpListener as Taken};
    let dir = temp("beside");
    let zone = crate::names::Zone::given(&dir, "t", doze_bind::Addressing::Off);
    let front = super::Front::new(&engine(&dir), std::sync::Arc::new(zone));
    let Ok(six) = Taken::bind("[::1]:0") else {
        return; // no IPv6 here
    };
    let port = six.local_addr().unwrap().port();
    let four = SocketAddr::from((doze_bind::LOOPBACK, port));
    let both = || front.on_loopback(("db", "main"), super::Transport::Tcp, four);
    assert_eq!(both().unwrap_err().1, six.local_addr().unwrap());
    drop(six);
    let _four = Taken::bind(four).unwrap();
    assert_eq!(both().unwrap_err().1, four);
    let _ = std::fs::remove_dir_all(&dir);
}
