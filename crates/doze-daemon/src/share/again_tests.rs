#![allow(clippy::unwrap_used)]

use super::*;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::Notify;

/// A daemon that lives as long as it is told each time it is started, and leaves what it is told.
struct Fake {
    from: Instant,
    /// How long each run is, in order, and what it leaves; the last is repeated.
    runs: Vec<(Duration, Left)>,
    run: AtomicUsize,
    running: Mutex<bool>,
    started: Mutex<Vec<u64>>,
    fails: AtomicUsize,
    needed: Notify,
    /// When the apps were told that there is none.
    absent: Mutex<Vec<u64>>,
}

impl Fake {
    fn new(runs: Vec<(Duration, Left)>) -> Fake {
        Fake {
            from: Instant::now(),
            runs,
            run: AtomicUsize::new(0),
            running: Mutex::new(true),
            started: Mutex::default(),
            fails: AtomicUsize::new(0),
            needed: Notify::new(),
            absent: Mutex::default(),
        }
    }

    fn now(&self) -> (Duration, Left) {
        let at = self.run.load(Ordering::SeqCst).min(self.runs.len() - 1);
        self.runs.get(at).copied().unwrap()
    }

    fn started(&self) -> Vec<u64> {
        self.started.lock().unwrap().clone()
    }
}

impl Watched for Fake {
    fn until_gone(&self) -> BoxFuture<'_, Option<Duration>> {
        Box::pin(async {
            if !*self.running.lock().unwrap() {
                return None;
            }
            let (lives, _) = self.now();
            tokio::time::sleep(lives).await;
            *self.running.lock().unwrap() = false;
            Some(lives)
        })
    }
    fn left(&self) -> Left {
        self.now().1
    }
    fn start(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async {
            let at = self.from.elapsed().as_secs();
            self.started.lock().unwrap().push(at);
            if self.fails.load(Ordering::SeqCst) > 0 {
                self.fails.fetch_sub(1, Ordering::SeqCst);
                return Err("no".into());
            }
            self.run.fetch_add(1, Ordering::SeqCst);
            *self.running.lock().unwrap() = true;
            Ok(())
        })
    }
    fn back(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
    fn absent<'a>(&'a self, _: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {
            let at = self.from.elapsed().as_secs();
            self.absent.lock().unwrap().push(at);
        })
    }
    fn needed(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.needed.notified())
    }
    fn say(&self, _: &str) {}
}

async fn watched(it: &Fake, secs: u64) {
    let _ = tokio::time::timeout(Duration::from_secs(secs), keep(it)).await;
}

const AT_ONCE: Duration = Duration::ZERO;

#[tokio::test(start_paused = true)]
async fn one_that_crashes_as_it_starts_is_started_at_once_then_after_1s_doubling_to_30s() {
    let it = Fake::new(vec![(AT_ONCE, Left::Crashed)]);
    watched(&it, 125).await;
    assert_eq!(it.started(), [0, 1, 3, 7, 15, 31, 61, 91, 121]);
}

/// A start that fails is one more crash to it: it is tried again, later.
#[tokio::test(start_paused = true)]
async fn a_start_that_fails_is_tried_again_later() {
    let it = Fake::new(vec![
        (AT_ONCE, Left::Crashed),
        (Duration::from_secs(9000), Left::Crashed),
    ]);
    it.fails.store(2, Ordering::SeqCst);
    watched(&it, 600).await;
    assert_eq!(it.started(), [0, 1, 3]);
    assert_eq!(
        *it.absent.lock().unwrap(),
        [0, 1],
        "the apps do not wait for it"
    );
}

#[tokio::test(start_paused = true)]
async fn one_that_ran_a_while_is_started_at_once_again() {
    let it = Fake::new(vec![
        (AT_ONCE, Left::Crashed),
        (AT_ONCE, Left::Crashed),
        (Duration::from_secs(60), Left::Crashed),
        (Duration::from_secs(59), Left::Crashed),
        (Duration::from_secs(9000), Left::Crashed),
    ]);
    watched(&it, 600).await;
    // At once, +1; it lives 60 s: at once; it lives 59 s: +1.
    assert_eq!(it.started(), [0, 1, 61, 121]);
    assert!(it.absent.lock().unwrap().is_empty());
}

/// Stopped on purpose, it is left alone for as long as nothing needs it; started by what did, it is watched again.
#[tokio::test(start_paused = true)]
async fn one_that_was_stopped_is_not_started() {
    let it = Fake::new(vec![
        (Duration::from_secs(5), Left::Stopped),
        (Duration::from_secs(5), Left::Crashed),
        (Duration::from_secs(9000), Left::Crashed),
    ]);
    let need = async {
        tokio::time::sleep(Duration::from_secs(1000)).await;
        assert!(it.started().is_empty());
        it.run.store(1, Ordering::SeqCst);
        *it.running.lock().unwrap() = true;
        it.needed.notify_one();
    };
    tokio::join!(watched(&it, 2000), need);
    assert_eq!(it.started(), [1005], "it crashed 5 s after it was needed");
    assert_eq!(
        *it.absent.lock().unwrap(),
        [15],
        "10 s after it was stopped"
    );
}
