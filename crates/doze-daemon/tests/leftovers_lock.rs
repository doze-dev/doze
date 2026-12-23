//! `doze down`'s sweep of what a stopped daemon left runs only under the lock a daemon holds for its life: with a
//! daemon running or starting, the processes its records name are its own and nothing is swept.
#![allow(clippy::unwrap_used)]

#[test]
fn nothing_is_swept_while_a_daemon_holds_its_lock() {
    let data = std::env::temp_dir().join(format!("dz-daemon-lock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let run = data.join("run");
    std::fs::create_dir_all(&run).unwrap();
    // A record that names nothing alive: a sweep removes it, so its staying shows no sweep ran.
    let record = run.join("backend-db.pid");
    std::fs::write(&record, "1999999999\n1\nterm 100\n").unwrap();
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(run.join("doze.daemon.lock"))
        .unwrap();
    held.try_lock().unwrap();
    let mut said = Vec::new();
    let refused = doze_daemon::stop_leftovers(&data, &mut |l| said.push(l));
    assert!(refused.is_err(), "{refused:?}");
    assert!(record.exists(), "a daemon's own record was swept");
    assert!(said.is_empty(), "{said:?}");
    drop(held);
    // No daemon: the sweep runs, finds nothing alive, and the record goes.
    assert_eq!(doze_daemon::stop_leftovers(&data, &mut |_| {}), Ok(None));
    if cfg!(unix) {
        assert!(!record.exists());
    }
    assert!(doze_daemon::leftovers_now(&data).is_empty());
    let _ = std::fs::remove_dir_all(&data);
}
