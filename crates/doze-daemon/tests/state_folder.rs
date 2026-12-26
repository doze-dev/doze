//! What runs in a state folder is what its daemon's lock proves; a daemon is asked to stop and never killed; a folder is
//! deleted only when nobody has it, looked at once more under the lock. Every process here is one the test started.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use doze_daemon::ctl::{RunDir, StackLock};
use doze_daemon::state_folder::{Runs, STOP_WAIT, delete, runs, serves, stop};
use std::fs::File;
use std::io::Write as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

struct World {
    tmp: tempfile::TempDir,
    children: Vec<Child>,
}

impl Drop for World {
    fn drop(&mut self) {
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("josé/.doze/projects")).unwrap();
        World {
            tmp,
            children: Vec::new(),
        }
    }

    fn home(&self) -> PathBuf {
        self.tmp.path().join("josé/.doze")
    }

    /// A state folder with some data in it.
    fn folder(&self, name: &str) -> PathBuf {
        let dir = self.home().join("projects").join(name);
        std::fs::create_dir_all(dir.join("run")).unwrap();
        std::fs::write(dir.join("data"), "x").unwrap();
        dir
    }

    /// One that leads its own group, as a daemon does; its pid.
    fn leader(&mut self) -> u32 {
        let child = Command::new("sleep").arg("60").process_group(0).spawn();
        self.children.push(child.unwrap());
        self.children.last().unwrap().id()
    }
}

/// The daemon's lock of `dir`, held, with `said` in it.
fn held(dir: &Path, said: &str) -> File {
    let mut lock = File::create(dir.join("run/doze.daemon.lock")).unwrap();
    let from = Instant::now();
    // A child that another test starts has a copy of it until its exec.
    while lock.try_lock().is_err() {
        assert!(from.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    lock.write_all(said.as_bytes()).unwrap();
    lock
}

fn mark(pid: u32) -> String {
    doze_os::identity::mark(pid).unwrap()
}

#[test]
fn only_the_lock_says_what_runs() {
    let mut w = World::new();
    let dir = w.folder("shop-1");
    assert_eq!(runs(&dir), Runs::Nothing, "no lock was ever made");
    let pid = w.leader();
    let its = mark(pid);
    let proven = Runs::Daemon {
        pid,
        mark: its.clone(),
    };
    let me = std::process::id();
    let cases = [
        (format!("{pid} {its}"), proven.clone()),
        (format!("{pid} {its}\nserves /work/shop\n"), proven),
        (format!("{pid} 1.0"), Runs::Somebody),
        (format!("{pid}\nserves /work/shop"), Runs::Somebody),
        (String::new(), Runs::Somebody),
        ("down\nserves /work/shop".to_owned(), Runs::Somebody),
    ];
    for (said, want) in cases {
        let lock = held(&dir, &said);
        assert_eq!(runs(&dir), want, "{said:?}");
        lock.unlock().unwrap();
        assert_eq!(runs(&dir), Runs::Nothing, "{said:?}, and let go");
    }
    // A pid file alone proves nobody; one that may be an older doze's daemon is somebody.
    let file = dir.join("run/doze.pid");
    for (pid, want) in [
        (999_999_999, Runs::Nothing),
        (me, Runs::Nothing),
        (pid, Runs::Somebody),
    ] {
        std::fs::write(&file, format!("{pid}\n")).unwrap();
        // A test may be the leader of its group.
        if pid != me || !doze_os::process::leads_own_group(me) {
            assert_eq!(runs(&dir), want, "{pid}");
        }
    }
}

#[test]
fn the_project_stays_on_the_record_through_a_down() {
    let w = World::new();
    let dir = w.folder("shop-1");
    assert_eq!(serves(&dir), None);
    drop(held(&dir, "12 1.0\nserves /wörk/my shop\n"));
    assert_eq!(serves(&dir), Some("/wörk/my shop".into()));
    doze_daemon::stop_leftovers(&dir, &mut |_| {}).unwrap();
    assert_eq!(serves(&dir), Some("/wörk/my shop".into()));
}

/// Longer than the 5 s after which a daemon was once killed: its services had less than their own time to end.
#[test]
fn a_daemon_is_waited_for_and_never_killed_and_what_it_left_goes_too() {
    let mut w = World::new();
    let dir = w.folder("old-1");
    let ended = w.tmp.path().join("ended");
    let script = format!(
        "trap 'sleep 6; echo yes > \"{}\"; exit 0' TERM; while :; do sleep 0.1; done",
        ended.display()
    );
    let mut daemon = Command::new("/bin/sh")
        .args(["-c", &script])
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = daemon.id();
    let its = mark(pid);
    // Its trap is set.
    std::thread::sleep(Duration::from_millis(500));
    let app = w.leader();
    let record = format!("{app}\n1\nterm 2000\nmark {}\n", mark(app));
    std::fs::write(dir.join("run/backend-api.pid"), record).unwrap();
    let lock = held(&dir, &format!("{pid} {its}"));
    let ends = std::thread::spawn(move || {
        let status = daemon.wait();
        drop(lock);
        status
    });
    let mut reaped = w.children.pop().unwrap();
    let reaps = std::thread::spawn(move || reaped.wait());
    let mut said = Vec::new();
    let left = stop(&dir, (pid, &its), &mut |l| said.push(l));
    assert_eq!(left, Ok(Vec::new()), "{said:?}");
    assert!(ends.join().unwrap().unwrap().success(), "it was killed");
    assert!(ended.exists());
    assert!(reaps.join().unwrap().is_ok(), "the app runs on");
    assert!(said.iter().any(|l| l.contains("is stopping what it runs")));
    assert!(STOP_WAIT > Duration::from_secs(150));
}

#[test]
fn one_that_is_not_proven_is_not_asked() {
    let mut w = World::new();
    let dir = w.folder("old-1");
    let pid = w.leader();
    let its = mark(pid);
    // Nobody holds the lock.
    let said = stop(&dir, (pid, &its), &mut |_| {}).unwrap_err();
    assert!(said.contains("could not be proven"), "{said}");
    // Another has the number by now: its daemon has stopped.
    assert_eq!(stop(&dir, (pid, "1.0"), &mut |_| {}), Ok(Vec::new()));
    assert!(doze_os::process::alive(pid));
}

/// Whatever the list said: each of these came after the look, or was never in it.
#[test]
fn a_folder_that_anybody_has_is_not_deleted() {
    let mut w = World::new();
    let home = w.home();
    let refused = |dir: &Path, why: &str| {
        let said = delete(&home, dir).unwrap_err();
        assert!(said.contains(why), "{why}: {said}");
        assert!(dir.join("data").exists(), "{why}");
    };
    // A daemon that starts has the lock, and no pid file yet.
    let starting = w.folder("starting-1");
    let lock = held(&starting, "");
    refused(&starting, "is in use");
    drop(lock);
    // A `doze up` is about to start it.
    let taken = StackLock::take(&RunDir::of(&starting)).unwrap();
    refused(&starting, "is in use");
    drop(taken);
    let pid = w.leader();
    let old = w.folder("old-doze-1");
    std::fs::write(old.join("run/doze.pid"), format!("{pid}\n")).unwrap();
    refused(&old, "is in use");
    let killed = w.folder("killed-1");
    let record = format!("{pid}\n1\nterm 2000\nmark {}\n", mark(pid));
    std::fs::write(killed.join("run/backend-db.pid"), record).unwrap();
    refused(&killed, "is in use");
    let listed = w.folder("listed-1");
    std::fs::write(listed.join("project.json"), "{}").unwrap();
    refused(&listed, "belongs to a listed stack");
    let shares = w.folder("old-2");
    std::fs::write(shares.join("shares.json"), "{}").unwrap();
    refused(&shares, "projects share");
    // The record is gone, and only the name is left to say whose it is.
    let shared = w.folder("Shared-1a2b3c4d");
    refused(&shared, "projects share");
    let served = w.folder("odd-1");
    let says = format!("1 1.0\nserves {}\n", home.join("shared").display());
    drop(held(&served, &says));
    refused(&served, "projects share");
    // Not a state folder of this home.
    let other = w.tmp.path().join("work");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("data"), "x").unwrap();
    refused(&other, "is not a doze state folder");
    let link = home.join("projects/link-1");
    std::os::unix::fs::symlink(&other, &link).unwrap();
    refused(&link, "is not a doze state folder");
    assert!(delete(&home, &home.join("projects/old-2/..")).is_err());
    assert!(delete(&home, &home.join("projects")).is_err());
    assert!(shares.exists());
}

#[test]
fn one_that_nobody_has_is_deleted_whole() {
    let w = World::new();
    for (name, said) in [("old-1", None), ("old-2", Some("12 1.0\nserves /gone\n"))] {
        let dir = w.folder(name);
        if let Some(said) = said {
            drop(held(&dir, said));
            std::fs::write(dir.join("run/doze.pid"), "999999999\n").unwrap();
        }
        assert_eq!(delete(&w.home(), &dir), Ok(()));
        assert!(!dir.exists());
    }
}
