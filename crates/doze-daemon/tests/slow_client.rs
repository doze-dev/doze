//! A client that stops reading holds back neither another client nor the runtime's workers (what supervises every
//! service), and is not cut off for it: once it reads again, it is answered.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)] // test code

#[path = "support/control.rs"]
mod control;

use control::{Raw, daemon};
use doze_daemon::Limits;
use doze_os::local::LocalStream;
use std::io::{BufRead, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How late a 10 ms tick on the runtime runs, at most, while `probe` lives: a worker held by blocking work shows here
/// (the engine's supervision, its timers and its child watches, runs on the same two workers).
struct Lag {
    worst_us: Arc<AtomicU64>,
    task: tokio::task::JoinHandle<()>,
}

impl Lag {
    fn probe() -> Lag {
        let worst_us = Arc::new(AtomicU64::new(0));
        let w = Arc::clone(&worst_us);
        let task = tokio::spawn(async move {
            let tick = Duration::from_millis(10);
            loop {
                let at = Instant::now();
                tokio::time::sleep(tick).await;
                let late = at.elapsed().saturating_sub(tick);
                w.fetch_max(u64::try_from(late.as_micros()).unwrap(), Ordering::SeqCst);
            }
        });
        Lag { worst_us, task }
    }
    fn worst(self) -> Duration {
        self.task.abort();
        Duration::from_micros(self.worst_us.load(Ordering::SeqCst))
    }
}

/// A client floods requests and streams and reads nothing. Another client's status still answers, the runtime's
/// workers stay free, and the slow client is not cut off: once it reads again, it is answered.
///
/// WHY the bounds are 2 s: shared CI runners stall for hundreds of milliseconds under load, and on this Mac the slowest
/// status is under a millisecond and the tick under 3 ms late. The measurement lasts at least [`MEASURED`] (4 s) and
/// the slow client reads nothing for all of it, so a worker held by a write to it would be held all that time: the
/// tick would be 4 s late, and with both workers held no status would answer at all. 2 s is well clear of both.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_that_stops_reading_starves_nobody() {
    let Some((_d, s, sock)) = daemon("slow", Limits::default()) else {
        return;
    };
    let slow = Raw::greeted(&sock);
    let later = slow.w.try_clone().unwrap();
    let flooding = Arc::new(AtomicBool::new(true));
    let flood = flood(&slow, &flooding);
    // Long enough for the slow client's socket buffers and its queue to fill.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let lag = Lag::probe();
    let client = doze_control::Client::socket(&sock);
    let asked = tokio::task::spawn_blocking(move || {
        let c = client.dial().unwrap();
        let mut worst = Duration::ZERO;
        let from = Instant::now();
        while from.elapsed() < MEASURED {
            let at = Instant::now();
            assert_eq!(c.snapshot().unwrap().stack, "t");
            worst = worst.max(at.elapsed());
            std::thread::sleep(Duration::from_millis(20));
        }
        worst
    });
    let worst_status = asked.await.unwrap();
    let worst_lag = lag.worst();
    eprintln!("other client's slowest status: {worst_status:?}; worst runtime lag: {worst_lag:?}");
    assert!(
        worst_status < Duration::from_secs(2),
        "another client waited {worst_status:?} for a status behind a client that reads nothing"
    );
    assert!(
        worst_lag < Duration::from_secs(2),
        "a runtime worker was held for {worst_lag:?} by a client that reads nothing"
    );
    // The slow client reads again: everything it was owed arrives, then the answer to a new request. It was never
    // disconnected.
    flooding.store(false, Ordering::SeqCst);
    let answered = tokio::task::spawn_blocking(move || reads_again(slow, later, flood))
        .await
        .unwrap();
    assert!(
        answered,
        "the slow client was not answered once it read again"
    );
    s.stop();
}

/// How long the starving test measures while the slow client reads nothing: twice its bounds.
const MEASURED: Duration = Duration::from_secs(4);

/// Writes 8 streams (every 250 ms) and then status requests on `c`, from a thread, until `go` turns false or the
/// daemon stops reading (it has no room left to answer).
fn flood(c: &Raw, go: &Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    let mut w = c.w.try_clone().unwrap();
    let f = Arc::clone(go);
    std::thread::spawn(move || {
        // Streams that send every 250 ms, then status requests until the daemon stops reading (it has no room left
        // to answer).
        for id in 1..=8u64 {
            let line = format!(
                "{{\"id\":{id},\"op\":\"subscribe\",\"topics\":[\"stats\",\"instances\"],\"interval\":\"250ms\"}}\n"
            );
            if w.write_all(line.as_bytes()).is_err() {
                return;
            }
        }
        let mut id = 100u64;
        while f.load(Ordering::SeqCst) {
            let line = format!("{{\"id\":{id},\"op\":\"status\"}}\n");
            if w.write_all(line.as_bytes()).is_err() {
                return;
            }
            id += 1;
        }
    })
}

/// Reads everything owed to `slow` while `flood` ends, then asks one more status on `later` (its write half): whether
/// that is answered.
fn reads_again(mut slow: Raw, mut later: LocalStream, flood: std::thread::JoinHandle<()>) -> bool {
    let (got, answered) = std::sync::mpsc::channel();
    let done = Arc::new(AtomicBool::new(false));
    let d = Arc::clone(&done);
    let drain = std::thread::spawn(move || {
        while !d.load(Ordering::SeqCst) {
            let mut line = String::new();
            match slow.r.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) if line.starts_with("{\"id\":999999,") && line.contains("\"response\"") => {
                    let _ = got.send(true);
                    return;
                }
                Ok(_) => {}
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(_) => break,
            }
        }
        let _ = got.send(false);
    });
    flood.join().unwrap();
    later
        .write_all(b"{\"id\":999999,\"op\":\"status\"}\n")
        .unwrap();
    // Wide: it only has to arrive; a missing answer fails here, a slow one does not.
    let ok = answered.recv_timeout(Duration::from_secs(60)) == Ok(true);
    done.store(true, Ordering::SeqCst);
    drop(later);
    let _ = drain.join();
    ok
}
