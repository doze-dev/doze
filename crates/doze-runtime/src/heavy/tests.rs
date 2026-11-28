use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::*;

/// doze-aws's pool: one serving thread and eight blocking ones.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .max_blocking_threads(8)
        .build()
        .unwrap()
}

/// Eight jobs that each hold their thread until their sender is dropped, counting how many run at once.
fn blockers() -> (
    Vec<mpsc::Sender<()>>,
    Vec<impl FnOnce() + Send + 'static>,
    Arc<AtomicUsize>,
) {
    let running = Arc::new(AtomicUsize::new(0));
    let mut senders = Vec::new();
    let mut jobs = Vec::new();
    for _ in 0..8 {
        let (release, wait) = mpsc::channel::<()>();
        senders.push(release);
        let running = Arc::clone(&running);
        jobs.push(move || {
            running.fetch_add(1, Ordering::SeqCst);
            // WHY: the sender is dropped to let go.
            wait.recv().ok();
            running.fetch_sub(1, Ordering::SeqCst);
        });
    }
    (senders, jobs, running)
}

/// What an open does: a short job on the blocking pool. `true` when it ran within two seconds.
async fn opens() -> bool {
    tokio::time::timeout(Duration::from_secs(2), tokio::task::spawn_blocking(|| ()))
        .await
        .is_ok()
}

/// The problem: eight plain blocking jobs hold the whole pool, and an open waits for one of them to end.
#[test]
fn eight_plain_blocking_jobs_starve_an_open() {
    runtime().block_on(async {
        let (senders, jobs, running) = blockers();
        let handles: Vec<_> = jobs.into_iter().map(tokio::task::spawn_blocking).collect();
        while running.load(Ordering::SeqCst) < 8 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(!opens().await, "the pool is full");
        drop(senders);
        for h in handles {
            h.await.unwrap();
        }
    });
}

/// The fix: eight heavy jobs run four at a time, and an open still finds a thread while the other four wait their turn.
#[test]
fn an_open_runs_while_eight_heavy_jobs_wait() {
    runtime().block_on(async {
        let (senders, jobs, running) = blockers();
        let handles: Vec<_> = jobs
            .into_iter()
            .map(|job| tokio::spawn(heavy(job)))
            .collect();
        while running.load(Ordering::SeqCst) < HEAVY_TURNS {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(free_turns(), 0);
        assert!(opens().await, "four threads are left for open and close");
        assert_eq!(
            running.load(Ordering::SeqCst),
            HEAVY_TURNS,
            "four at a time"
        );
        drop(senders);
        for h in handles {
            h.await.unwrap().unwrap();
        }
        assert_eq!(free_turns(), HEAVY_TURNS);
    });
}
