//! A lock that was let go of is free at once, also while other threads start programs: each has a copy of every open file
//! until it runs, and a lock that is only closed lasts as long as that copy.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn the_daemon_lock_is_free_once_the_leftovers_are_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("run");
    std::fs::create_dir_all(&run).unwrap();
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    Command::new("true").status().unwrap();
                }
            });
        }
        let mut held = 0;
        for _ in 0..500 {
            doze_daemon::stop_leftovers(dir.path(), &mut |_| {}).unwrap();
            let lock = doze_os::fs::try_lock(&run.join("doze.daemon.lock")).unwrap();
            held += usize::from(lock.is_none());
        }
        done.store(true, Ordering::Relaxed);
        assert_eq!(held, 0, "of 500 times it was held still");
    });
}
