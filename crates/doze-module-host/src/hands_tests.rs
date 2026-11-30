#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::services::BoxFuture;
use doze_module_proto::msg::instance::Address;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

/// Counts live holds; a hold gives its count back when dropped.
#[derive(Default)]
struct Counter(Arc<AtomicI64>);

struct Hold(Arc<AtomicI64>);
impl Drop for Hold {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Backends for Counter {
    fn boot<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<Address, Error>> {
        Box::pin(async { Ok(Address::Unix("/s".into())) })
    }
    /// `gone` is an instance no longer declared: nothing is counted for it.
    fn acquire(&self, instance: &str) -> Option<Held> {
        if instance == "gone" {
            return None;
        }
        self.0.fetch_add(1, Ordering::SeqCst);
        Some(Box::new(Hold(self.0.clone())))
    }
}

/// One step of a hand-off's life, as the module or the host takes it.
#[derive(Debug, Clone, Copy)]
enum Step {
    Acquire,
    Release,
    /// A callback naming another instance than the hand-off's.
    AcquireOther,
    /// The call ends (answered, failed, dropped, or the module gone).
    Close,
}
use Step::{Acquire, AcquireOther, Close, Release};

/// A step, whether it is accepted, and the count after it.
type Row = (Step, bool, i64);

/// Each path a connection's count can take, by name.
const TABLE: &[(&str, &[Row])] = &[
    (
        "spliced, released, answered",
        &[(Acquire, true, 1), (Release, true, 0), (Close, true, 0)],
    ),
    (
        "spliced, module gone before releasing",
        &[(Acquire, true, 1), (Close, true, 0)],
    ),
    (
        "never spliced (client gone mid-wake, a refused startup, a cancel request)",
        &[(Close, true, 0)],
    ),
    (
        "released twice",
        &[
            (Acquire, true, 1),
            (Release, true, 0),
            (Release, false, 0),
            (Close, true, 0),
        ],
    ),
    (
        "released without an acquire",
        &[(Release, false, 0), (Close, true, 0)],
    ),
    (
        "acquired after the call ended",
        &[(Close, true, 0), (Acquire, false, 0), (Release, false, 0)],
    ),
    (
        "two connections on one hand-off, one released, then the module gone",
        &[
            (Acquire, true, 1),
            (Acquire, true, 2),
            (Release, true, 1),
            (Close, true, 0),
        ],
    ),
    (
        "a callback for another instance",
        &[(AcquireOther, false, 0), (Close, true, 0)],
    ),
    (
        "closed twice",
        &[(Acquire, true, 1), (Close, true, 0), (Close, true, 0)],
    ),
];

#[test]
fn every_path_gives_its_count_back_exactly_once_and_never_below_zero() {
    let count = Arc::new(AtomicI64::new(0));
    let backends = Counter(count.clone());
    let hands = Hands::default();
    let mut id = 0u32;
    // Each path twice, on the same ledger and counter: a leak or a double release shows on the second run.
    for round in 0..2 {
        for (path, steps) in TABLE {
            id += 1;
            hands.open(id, "db");
            for (n, &(step, accepted, after)) in steps.iter().enumerate() {
                let r = match step {
                    Acquire => hands.acquire(Some(id), "db", &backends),
                    AcquireOther => hands.acquire(Some(id), "cache", &backends),
                    Release => hands.release(Some(id), "db"),
                    Close => {
                        hands.close(id);
                        Ok(())
                    }
                };
                assert_eq!(
                    r.is_ok(),
                    accepted,
                    "round {round}, {path}, step {n} ({step:?}): {r:?}"
                );
                let now = count.load(Ordering::SeqCst);
                assert!(now >= 0, "round {round}, {path}: the count went below zero");
                assert_eq!(now, after, "round {round}, {path}, step {n} ({step:?})");
            }
            assert_eq!(count.load(Ordering::SeqCst), 0, "{path} leaked");
        }
    }
    assert_eq!(hands.open_count(), 0, "every hand-off was closed");
}

#[test]
fn a_callback_naming_no_call_counts_nothing() {
    let count = Arc::new(AtomicI64::new(0));
    let backends = Counter(count.clone());
    let hands = Hands::default();
    assert!(hands.acquire(None, "db", &backends).is_err());
    assert!(hands.acquire(Some(7), "db", &backends).is_err());
    assert!(hands.release(None, "db").is_err());
    assert_eq!(count.load(Ordering::SeqCst), 0);
}

#[test]
fn the_guard_closes_its_hand_off_and_gives_back_what_it_held() {
    let count = Arc::new(AtomicI64::new(0));
    let backends = Counter(count.clone());
    let hands = Hands::default();
    {
        let closing = Closing {
            hands: &hands,
            id: std::sync::OnceLock::new(),
        };
        hands.open(3, "db");
        closing.id.set(3).unwrap();
        hands.acquire(Some(3), "db", &backends).unwrap();
        hands.acquire(Some(3), "db", &backends).unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }
    assert_eq!(count.load(Ordering::SeqCst), 0);
    assert_eq!(hands.open_count(), 0);
}

/// A connection the host could not count (its instance removed, or no engine yet) is still the module's to release:
/// the release pairs with it and is not refused (the daemon would log the hand-off as failed), and a second one is.
#[test]
fn an_uncounted_connection_still_pairs_its_release() {
    let count = Arc::new(AtomicI64::new(0));
    let backends = Counter(count.clone());
    let hands = Hands::default();
    for id in [1, 2] {
        hands.open(id, "gone");
        hands.acquire(Some(id), "gone", &backends).unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 0);
        hands.release(Some(id), "gone").unwrap();
        assert!(hands.release(Some(id), "gone").is_err(), "a second release");
        assert_eq!(hands.close(id), 0);
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }
    assert_eq!(hands.open_count(), 0);
}
