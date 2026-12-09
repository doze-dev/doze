//! Weight: how often a stack daemon that stood back for the network daemon wakes, against one standing by behind a
//! bind it lost (how every program waited before). The timers alone are `standby`'s paused-clock tests.

use super::*;

/// How many times a stack's daemon looks (each look is one wakeup) while the network daemon holds the resolver and
/// `writes` changes land in the registry's folder: standing by behind a bind it lost, as before (`stood_back` false: its
/// record points nowhere, so it never stands back), or standing back on purpose.
async fn looks(stood_back: bool, writes: u32) -> u32 {
    let p = Place::new();
    let netd = netd_up(&p).await;
    let prefer = Arc::new(if stood_back {
        p.prefer()
    } else {
        Prefer::at(p.home.join("no-such-record"), &p.dns.to_string())
    });
    let d = p.serve("doze", Some(Arc::clone(&prefer)));
    tokio::time::sleep(Duration::from_millis(800)).await;
    let start = prefer.looks();
    for _ in 0..writes {
        p.poke();
        // Past the quick retries (SOON × SOON_TRIES), well short of any timer.
        tokio::time::sleep(Duration::from_millis(700)).await;
    }
    let n = prefer.looks() - start;
    assert!(!d.holding());
    d.close().await;
    netd.term().await;
    n
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_daemon_standing_back_looks_once_per_change() {
    if !Watch::notifies() {
        return;
    }
    let writes = 5;
    let before = looks(false, writes).await;
    let after = looks(true, writes).await;
    eprintln!(
        "a stack daemon's resolver looks over {writes} registry changes: before {before}, after {after}"
    );
    // Once per change; before, also SOON_TRIES more times after every change.
    assert!(after <= writes + 1, "after: {after}");
    assert!(before >= writes * (1 + SOON_TRIES) - 1, "before: {before}");
}
