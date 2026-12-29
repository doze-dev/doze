//! Who `down`, `update` and `sync` take for the daemon ([`identify`]), for each thing the daemon lock and the pid
//! file can say. All three signal only the pid this answers.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::{Found, PID_WAIT, by_lock, identify};
use doze_projects::StackKey;
use std::io::Write as _;
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command};

struct Case {
    key: StackKey,
    /// A process that leads its own group, as a daemon does, and one that does not.
    leader: Child,
    follower: Child,
    home: std::path::PathBuf,
}

impl Case {
    fn new(tag: &str) -> Case {
        let home = std::env::temp_dir().join(format!("dzc-identify-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let key = StackKey::for_config(&home, &home.join("project/doze.hcl"));
        std::fs::create_dir_all(key.run_dir()).unwrap();
        let leader = Command::new("sleep")
            .arg("60")
            .process_group(0)
            .spawn()
            .unwrap();
        let follower = Command::new("sleep").arg("60").spawn().unwrap();
        Case {
            key,
            leader,
            follower,
            home,
        }
    }

    /// The daemon lock, held, with `said` written in it.
    fn held(&self, said: &str) -> std::fs::File {
        let mut lock = std::fs::File::create(self.key.run_dir().join("doze.daemon.lock")).unwrap();
        // A lock this test let go a moment ago can still be held for an instant by a child another test is
        // starting: between its fork and its exec it has a copy of every open file of this process.
        let from = std::time::Instant::now();
        while lock.try_lock().is_err() {
            assert!(
                from.elapsed() < std::time::Duration::from_secs(5),
                "the lock stayed held"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        write!(lock, "{said}").unwrap();
        lock
    }

    fn pid_file(&self, pid: Option<u32>) {
        match pid {
            Some(pid) => std::fs::write(self.key.pid_file(), format!("{pid}\n")).unwrap(),
            None => drop(std::fs::remove_file(self.key.pid_file())),
        }
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        for child in [&mut self.leader, &mut self.follower] {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn named(pid: u32) -> String {
    format!("{pid} {}\n", doze_os::identity::mark(pid).unwrap())
}

/// The lock's holder, by its pid and mark, is the daemon: with no pid file (a daemon still starting) and with a pid
/// file that names somebody else (a stale one). The pid file's process is never signalled on the file's word.
#[test]
fn a_holder_that_names_itself_with_its_mark_is_the_daemon_whatever_the_pid_file_says() {
    let c = Case::new("named");
    let (l, f) = (c.leader.id(), c.follower.id());
    let _held = c.held(&named(l));
    for pid_file in [None, Some(l), Some(f), Some(std::process::id())] {
        c.pid_file(pid_file);
        assert_eq!(identify(&c.key), Some(l), "pid file {pid_file:?}");
    }
}

/// A pid in the lock proves nothing by itself: a process with another mark (the pid was a dead daemon's, and is now
/// somebody else's), or one that leads no group (never a daemon), is not signalled, whatever the pid file says.
#[test]
fn a_named_holder_with_another_mark_or_no_group_of_its_own_is_nobody() {
    let c = Case::new("stranger");
    let (l, f) = (c.leader.id(), c.follower.id());
    c.pid_file(Some(l));
    let held = c.held(&format!("{l} some-other-process\n"));
    assert_eq!(identify(&c.key), None, "the mark was not asked");
    drop(held);
    c.pid_file(Some(f));
    let _held = c.held(&named(f));
    assert_eq!(identify(&c.key), None, "the group was not asked");
}

/// A daemon from before the lock said who holds it: known by the pid file, as it always was (alive, started
/// before the file, leading its group). A holder that wrote a pid without a mark must also be that pid.
#[test]
fn a_holder_that_does_not_say_who_it_is_is_known_by_the_pid_file() {
    let c = Case::new("unnamed");
    let (l, f) = (c.leader.id(), c.follower.id());
    let held = c.held("");
    c.pid_file(None);
    assert_eq!(identify(&c.key), None);
    c.pid_file(Some(f));
    assert_eq!(identify(&c.key), None);
    c.pid_file(Some(l));
    assert_eq!(identify(&c.key), Some(l));
    drop(held);
    let held = c.held(&format!("{l}\n"));
    assert_eq!(identify(&c.key), Some(l));
    drop(held);
    let _held = c.held(&format!("{f}\n"));
    assert_eq!(identify(&c.key), None, "the lock names another process");
}

/// Nobody holds the lock, or a `doze down` does while it stops what a daemon left: there is no daemon, and nothing
/// is signalled, though the pid file and the lock file both name a live process that leads its group.
#[test]
fn with_the_lock_free_or_held_by_a_down_nobody_is_the_daemon() {
    let c = Case::new("free");
    let l = c.leader.id();
    c.pid_file(Some(l));
    assert_eq!(identify(&c.key), None);
    // What a daemon that was killed leaves: its words in the file, and no lock.
    std::fs::write(c.key.run_dir().join("doze.daemon.lock"), named(l)).unwrap();
    assert_eq!(
        identify(&c.key),
        None,
        "a lock file nobody holds was believed"
    );
    let _held = c.held("down\n");
    assert_eq!(identify(&c.key), None);
}

/// The daemon has ended, and a program that it was just starting has a copy of its lock for a moment longer.
#[test]
fn a_lock_that_outlives_its_daemon_for_a_moment_is_looked_at_again() {
    let mut c = Case::new("copy");
    let lock = c.held(&named(c.leader.id()));
    c.leader.kill().unwrap();
    c.leader.wait().unwrap();
    assert_eq!(identify(&c.key), None);
    let copy = std::thread::spawn(move || {
        std::thread::sleep(PID_WAIT / 4);
        drop(lock);
    });
    assert!(matches!(by_lock(&c.key), Found::Gone(_)));
    copy.join().unwrap();
}

/// It has its lock, and says who it is a moment later.
#[test]
fn a_daemon_that_has_not_said_yet_who_it_is_is_looked_at_again() {
    let c = Case::new("starts");
    let l = c.leader.id();
    let mut lock = c.held("");
    let says = std::thread::spawn(move || {
        std::thread::sleep(PID_WAIT / 4);
        write!(lock, "{}", named(l)).unwrap();
        lock
    });
    assert!(matches!(by_lock(&c.key), Found::Daemon(pid) if pid == l));
    drop(says.join().unwrap());
}

/// Whoever keeps it and cannot be proven is not signalled, and the wait for that ends.
#[test]
fn a_lock_that_a_stranger_keeps_is_refused_in_the_end() {
    let c = Case::new("keeps");
    let l = c.leader.id();
    let _held = c.held(&format!("{l} some-other-process\n"));
    let from = std::time::Instant::now();
    let Found::Held(who) = by_lock(&c.key) else {
        panic!("a stranger was taken for the daemon, or for nobody");
    };
    assert!(who.contains(&format!("pid {l} holds")), "{who}");
    assert!(from.elapsed() >= PID_WAIT && from.elapsed() < PID_WAIT * 5);
    assert!(doze_os::process::alive(l));
}

/// One that does not stop is named, and what to do about it does not cost data unsaid.
#[test]
fn a_daemon_that_does_not_stop_in_time_is_named_and_left_running() {
    let case = Case::new("slow");
    let pid = case.leader.id();
    let within = std::time::Duration::from_millis(300);
    let late = super::wait(&case.key, pid, within, &mut |_| {}).unwrap_err();
    assert!(
        late.message.contains(&format!("(pid {pid}) did not stop")),
        "{}",
        late.message
    );
    assert_eq!(late.id, crate::diag::ids::TOO_SLOW);
    let notes = late.notes.concat();
    assert!(
        notes.contains("doze down again waits on") && notes.contains("--now"),
        "{notes}"
    );
    assert!(doze_os::process::alive(pid));
}
