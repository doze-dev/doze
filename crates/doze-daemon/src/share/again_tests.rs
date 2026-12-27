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
    in_use: bool,
    /// When the apps were told that there is none.
    absent: Mutex<Vec<u64>>,
    /// When it was asked again for what the apps use.
    back: Mutex<Vec<u64>>,
    /// How long another stack takes to start it, when it is the one that does.
    others_start: Duration,
    /// How long a start may wait before another stack has it back.
    others_first: Option<Duration>,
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
            in_use: false,
            absent: Mutex::default(),
            back: Mutex::default(),
            others_start: Duration::ZERO,
            others_first: None,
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
    fn in_use(&self) -> bool {
        self.in_use
    }
    fn settled(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {
            tokio::time::sleep(self.others_start).await;
            self.run.fetch_add(1, Ordering::SeqCst);
            *self.running.lock().unwrap() = true;
        })
    }
    fn serves_within(&self, wait: Duration) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            let first = self.others_first.filter(|first| *first < wait);
            tokio::time::sleep(first.unwrap_or(wait)).await;
            if first.is_some() {
                self.run.fetch_add(1, Ordering::SeqCst);
                *self.running.lock().unwrap() = true;
            }
            first.is_some()
        })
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
        Box::pin(async {
            let at = self.from.elapsed().as_secs();
            self.back.lock().unwrap().push(at);
        })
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
        [0, 0, 1, 1],
        "the apps do not wait for it: neither for the start that failed nor for the next"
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
    assert_eq!(
        *it.absent.lock().unwrap(),
        [0, 120],
        "nobody has the ports while a start waits"
    );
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

/// Stopped while an app here is awake that uses one of its containers: nothing would start it, and the app would only fail. It
/// is started again as after a crash, and not over and over when somebody goes on stopping it.
#[tokio::test(start_paused = true)]
async fn one_that_was_stopped_under_an_app_is_started_again() {
    let mut it = Fake::new(vec![
        (Duration::from_secs(100), Left::Stopped),
        (Duration::from_secs(5), Left::Stopped),
        (Duration::from_secs(9000), Left::Crashed),
    ]);
    it.in_use = true;
    watched(&it, 600).await;
    assert_eq!(it.started(), [100, 106]);
    assert_eq!(*it.back.lock().unwrap(), [100, 106]);
}

/// Another stack's daemon was first to see the crash, and has the lock already when this one looks. What the apps here use
/// is asked for again all the same: the new daemon may not have it, or have it elsewhere.
#[tokio::test(start_paused = true)]
async fn one_that_another_stack_started_is_asked_again_too() {
    let mut it = Fake::new(vec![
        (Duration::from_secs(5), Left::Running),
        (Duration::from_secs(9000), Left::Crashed),
    ]);
    it.others_start = Duration::from_secs(3);
    watched(&it, 600).await;
    assert_eq!(*it.back.lock().unwrap(), [8]);
    assert!(it.started().is_empty());
    assert!(it.absent.lock().unwrap().is_empty());
}

/// However long another takes to stop or start it, the apps here are not left dialling for longer than [`GRACE`].
#[tokio::test(start_paused = true)]
async fn the_apps_do_not_wait_long_for_another_stack_either() {
    let mut it = Fake::new(vec![
        (Duration::from_secs(5), Left::Running),
        (Duration::from_secs(9000), Left::Crashed),
    ]);
    it.others_start = Duration::from_secs(60);
    watched(&it, 600).await;
    assert_eq!(*it.absent.lock().unwrap(), [15]);
    assert_eq!(*it.back.lock().unwrap(), [65]);
}

/// This stack saw it crash before and waits longer than another one: it looks at once when that one has it back.
#[tokio::test(start_paused = true)]
async fn a_wait_ends_when_another_stack_has_it_back() {
    let mut it = Fake::new(vec![
        (AT_ONCE, Left::Crashed),
        (AT_ONCE, Left::Crashed),
        (Duration::from_secs(9000), Left::Crashed),
    ]);
    it.others_first = Some(Duration::from_millis(250));
    watched(&it, 600).await;
    assert_eq!(it.started(), [0], "the second start was another's");
    assert_eq!(it.back.lock().unwrap().len(), 2);
}
