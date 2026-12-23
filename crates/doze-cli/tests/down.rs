//! `doze down` stops the daemon its pid file names (SIGTERM to that exact pid) only when that pid is still the daemon,
//! waits for it to go, and leaves no socket or pid file behind (proposal rule 8). Stand-in processes play the daemon
//! (in a group of its own, as the daemon's session is) and a stranger (not a group leader): the test's own children.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;

use doze_cli::Terminals;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus};
use std::thread::JoinHandle;

fn stack(sb: &fixture::Sandbox) -> doze_projects::StackKey {
    std::fs::write(sb.project().join("doze.hcl"), "stack = \"shop\"\n").unwrap();
    let key = doze_projects::StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    std::fs::create_dir_all(key.run_dir()).unwrap();
    key
}

/// The stack's daemon lock, held and naming `pid` with its mark as its holder: what a daemon does for its whole
/// life, and how `down` knows the daemon.
fn daemon_lock(key: &doze_projects::StackKey, pid: u32) -> std::fs::File {
    let mark = doze_os::identity::mark(pid).unwrap();
    lock_saying(key, &format!("{pid} {mark}"))
}

/// The stack's daemon lock, held, with `said` written in it.
fn lock_saying(key: &doze_projects::StackKey, said: &str) -> std::fs::File {
    use std::io::Write as _;
    let mut lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(key.run_dir().join("doze.daemon.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    writeln!(lock, "{said}").unwrap();
    lock
}

/// A `sleep` reaped as it ends, in a group of its own when `leader`.
fn sleeper(leader: bool) -> (u32, JoinHandle<ExitStatus>) {
    let mut cmd = Command::new("sleep");
    cmd.arg("30");
    if leader {
        cmd.process_group(0);
    }
    let mut child: Child = cmd.spawn().unwrap();
    (
        child.id(),
        std::thread::spawn(move || child.wait().unwrap()),
    )
}

/// Ends a sleeper however the test went, and says how it ended.
fn end(pid: u32, reaper: JoinHandle<ExitStatus>) -> Option<i32> {
    let _ = doze_os::process::kill(pid);
    reaper.join().unwrap().signal()
}

/// A daemon that holds the lock and has written no pid file yet (it is still starting) beside a pid file a dead
/// daemon left, whose pid is now another process's: `down` says a daemon is starting and stops that one, by the
/// lock; the pid file's process is not signalled.
#[test]
fn the_lock_names_the_daemon_whatever_the_pid_file_says() {
    let sb = fixture::Sandbox::new("down-starting");
    let key = stack(&sb);
    let (daemon, daemon_reaper) = sleeper(true);
    let (other, other_reaper) = sleeper(true);
    std::fs::write(key.pid_file(), format!("{other}\n")).unwrap();
    let lock = daemon_lock(&key, daemon);
    let ran = run(&sb, &["down"]);
    let other_survived = doze_os::process::alive(other);
    let daemon_ended = daemon_reaper.join().unwrap().signal();
    drop(lock);
    assert_eq!(end(other, other_reaper), Some(9));
    assert!(other_survived, "the pid file's process was signalled");
    assert_eq!(daemon_ended, Some(15), "the lock's holder was not stopped");
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let said = format!("{}{}", ran.stdout, ran.stderr);
    assert!(
        said.contains(&format!(
            "a doze daemon (pid {daemon}) is starting for this stack"
        )),
        "{said}"
    );
    assert!(!said.contains("not running"), "{said}");
}

/// The lock is held and names the pid file's process, which is a stranger: one that leads no group (a daemon
/// always does), then one whose mark is another (the pid was a daemon's once). Neither is signalled, nothing is
/// cleared, and `down` does not say "not running" while the lock is held: it fails and says why.
#[test]
fn a_held_lock_naming_a_stranger_signals_nobody_and_is_not_called_stopped() {
    for (tag, leader, right_mark) in [("nogroup", false, true), ("mark", true, false)] {
        let sb = fixture::Sandbox::new(&format!("down-held-{tag}"));
        let key = stack(&sb);
        let (pid, reaper) = sleeper(leader);
        std::fs::write(key.pid_file(), format!("{pid}\n")).unwrap();
        let _lock = match right_mark {
            true => daemon_lock(&key, pid),
            false => lock_saying(&key, &format!("{pid} another-process")),
        };
        let ran = run(&sb, &["down"]);
        let survived = doze_os::process::alive(pid);
        assert_eq!(end(pid, reaper), Some(9), "{tag}");
        assert!(
            survived,
            "{tag}: down signalled a process it could not prove"
        );
        assert_ne!(ran.code, 0, "{tag}: {}", ran.stdout);
        let said = format!("{}{}", ran.stdout, ran.stderr);
        assert!(
            said.contains("nothing was stopped or removed"),
            "{tag}: {said}"
        );
        assert!(said.contains(&format!("pid {pid} holds")), "{tag}: {said}");
        assert!(!said.contains("not running"), "{tag}: {said}");
        assert!(key.pid_file().exists(), "{tag}: the pid file was cleared");
    }
}

/// A daemon from before the lock said who holds it (the lock is held and empty): `down` knows it by its pid file,
/// as it always did, and stops it. A pid file naming a process that leads no group is still nobody's daemon.
#[test]
fn a_daemon_that_wrote_nothing_in_its_lock_is_stopped_by_its_pid_file() {
    let sb = fixture::Sandbox::new("down-unnamed");
    let key = stack(&sb);
    let (stranger, stranger_reaper) = sleeper(false);
    std::fs::write(key.pid_file(), format!("{stranger}\n")).unwrap();
    let lock = lock_saying(&key, "");
    let refused = run(&sb, &["down"]);
    let survived = doze_os::process::alive(stranger);
    assert_eq!(end(stranger, stranger_reaper), Some(9));
    assert!(survived, "down signalled a process that leads no group");
    assert_ne!(refused.code, 0, "{}", refused.stdout);

    let (daemon, reaper) = sleeper(true);
    std::fs::write(key.pid_file(), format!("{daemon}\n")).unwrap();
    let ran = run(&sb, &["--json", "down"]);
    let ended = reaper.join().unwrap().signal();
    drop(lock);
    assert_eq!(ended, Some(15), "not ended by SIGTERM");
    assert_eq!(ran.code, 0, "{}", ran.stderr);
}

/// A `sleep`, its pid in the pid file, reaped as it ends (as init reaps the detached daemon: a zombie would still
/// answer kill(pid, 0)). A `leader` stands in for a daemon: in a group of its own, and named in the daemon lock,
/// which is let go as it ends. Without it the pid file is a stale one, with no daemon behind it.
fn stand_in(key: &doze_projects::StackKey, leader: bool) -> (u32, JoinHandle<ExitStatus>) {
    let mut cmd = Command::new("sleep");
    cmd.arg("30");
    if leader {
        cmd.process_group(0);
    }
    let mut child: Child = cmd.spawn().unwrap();
    let pid = child.id();
    std::fs::write(key.pid_file(), format!("{pid}\n")).unwrap();
    let lock = leader.then(|| daemon_lock(key, pid));
    let reaper = std::thread::spawn(move || {
        let status = child.wait().unwrap();
        drop(lock);
        status
    });
    (pid, reaper)
}

fn run(sb: &fixture::Sandbox, args: &[&str]) -> fixture::Ran {
    let host = fixture::FakeHost::default();
    fixture::run(sb, &host, Terminals::default(), false, args)
}

#[test]
fn down_stops_the_daemon_by_its_pid_and_leaves_nothing() {
    let sb = fixture::Sandbox::new("down");
    let key = stack(&sb);
    let (pid, reaper) = stand_in(&key, true);
    // A socket file nobody listens on: what a daemon leaves when it is killed.
    std::fs::write(key.socket(), "").unwrap();
    let plan = run(&sb, &["down", "--dry-run"]);
    assert_eq!(plan.code, 0, "{}", plan.stderr);
    assert!(
        plan.stdout
            .contains(&format!("stop the daemon (pid {pid})")),
        "{}",
        plan.stdout
    );
    assert!(
        doze_os::process::alive(pid),
        "a dry run signalled the daemon"
    );
    let ran = run(&sb, &["--json", "down"]);
    if ran.code != 0 {
        let _ = doze_os::process::kill(pid);
    }
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let v: serde_json::Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(v["data"]["stopped"], true, "{}", ran.stdout);
    assert_eq!(
        reaper.join().unwrap().signal(),
        Some(15),
        "not ended by SIGTERM"
    );
    assert!(!key.pid_file().exists());
    assert!(!key.socket().exists());
}

#[test]
fn a_stale_pid_file_naming_a_stranger_signals_nobody() {
    let sb = fixture::Sandbox::new("down-stranger");
    let key = stack(&sb);
    // Not a group leader: not a daemon doze started, though alive under the recorded pid.
    let (pid, reaper) = stand_in(&key, false);
    let plan = run(&sb, &["down", "--dry-run"]);
    let ran = run(&sb, &["down"]);
    let survived = doze_os::process::alive(pid);
    let _ = doze_os::process::kill(pid);
    reaper.join().unwrap();
    assert!(survived, "down signalled a process it did not start");
    assert!(plan.stdout.contains("pid file"), "{}", plan.stdout);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(
        ran.stdout.contains("removed a leftover pid file"),
        "{}",
        ran.stdout
    );
    assert!(
        ran.stdout.ends_with("doze is not running\n"),
        "{}",
        ran.stdout
    );
}

#[test]
fn a_pid_file_of_another_users_process_is_stale_not_a_wall() {
    let sb = fixture::Sandbox::new("down-pid1");
    let key = stack(&sb);
    // pid 1 leads its group and started long before this file: it passes the identity check, and is not ours.
    std::fs::write(key.pid_file(), "1\n").unwrap();
    let ran = run(&sb, &["--json", "down"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let v: serde_json::Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(v["data"]["stopped"], false, "{}", ran.stdout);
    assert!(!key.pid_file().exists(), "the stale pid file was kept");
}

#[test]
fn leftovers_of_a_daemon_that_is_gone_are_removed_and_said() {
    let sb = fixture::Sandbox::new("down-gone");
    let key = stack(&sb);
    // A pid that cannot be alive: past any pid a system hands out.
    std::fs::write(key.pid_file(), "4294967295\n").unwrap();
    let ran = run(&sb, &["down"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(
        ran.stdout.contains("removed a leftover pid file"),
        "{}",
        ran.stdout
    );
    assert!(
        ran.stdout.ends_with("doze is not running\n"),
        "{}",
        ran.stdout
    );
    assert!(!key.pid_file().exists());
}

#[test]
fn a_daemon_that_does_not_stop_is_named_with_its_pid_after_twenty_seconds() {
    let sb = fixture::Sandbox::new("down-stuck");
    let key = stack(&sb);
    // A leader that ignores SIGTERM: what a daemon wedged in its shutdown looks like.
    let mut child = Command::new("sh")
        .args(["-c", "trap '' TERM; while :; do sleep 1; done"])
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = child.id();
    std::fs::write(key.pid_file(), format!("{pid}\n")).unwrap();
    let _lock = daemon_lock(&key, pid);
    let started = std::time::Instant::now();
    let ran = run(&sb, &["--json", "down"]);
    let waited = started.elapsed();
    let survived = doze_os::process::alive(pid);
    let _ = doze_os::process::kill(pid);
    let _ = child.wait();
    assert_eq!(ran.code, 8, "{}", ran.stdout);
    assert!(survived, "the stuck stand-in was stopped some other way");
    assert!(waited >= std::time::Duration::from_secs(20), "{waited:?}");
    let v: serde_json::Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(v["error"]["code"], "timeout", "{}", ran.stdout);
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains(&format!("(pid {pid}) did not stop")),
        "{}",
        ran.stdout
    );
    // Nothing is cleared while the daemon may still be there.
    assert!(key.pid_file().exists());
}

/// Go's `rememberDown`: what was awake is added to what `up` recorded, before the daemon is stopped.
#[test]
fn down_remembers_what_was_awake_for_the_next_up() {
    let sb = fixture::Sandbox::new("down-remember");
    let key = stack(&sb);
    std::fs::write(
        sb.project().join("doze.hcl"),
        "stack = \"shop\"\napp \"api\" { run = \"a\" }\napp \"worker\" { run = \"w\" }\napp \"web\" { run = \"x\" }\n",
    )
    .unwrap();
    doze_projects::update(key.dir(), |p| p.last_set = vec!["api".into()]).unwrap();
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/daemon/down-awake.ndjson");
    let script = doze_control::fixture::Script::load(&script).unwrap();
    let daemon = doze_control::fixture::FixtureDaemon::start(&key.socket(), script).unwrap();
    let (pid, reaper) = stand_in(&key, true);
    let ran = run(&sb, &["down"]);
    // `down` removed its socket, so the fixture could not wake its accept loop to shut it down: left to the process.
    std::mem::forget(daemon);
    if ran.code != 0 {
        let _ = doze_os::process::kill(pid);
    }
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    reaper.join().unwrap();
    let r = doze_projects::load(key.dir()).unwrap().unwrap();
    assert_eq!(r.last_set, ["api", "worker"]);
    assert!(r.last_down.is_some());
    assert_eq!(r.name, "shop");
}

#[test]
fn down_with_nothing_running_still_records_the_down() {
    let sb = fixture::Sandbox::new("down-record");
    let key = stack(&sb);
    let ran = run(&sb, &["down"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let r = doze_projects::load(key.dir()).unwrap().unwrap();
    assert!(r.last_down.is_some() && r.last_set.is_empty());
}

/// Better than Go (owner may veto): a doze.hcl that does not load does not keep `down` from stopping the stack (Go
/// exited 5 and left it running); a warning names the config's error, and nothing is remembered.
#[test]
fn a_broken_doze_hcl_still_stops_the_stack_with_a_warning() {
    let sb = fixture::Sandbox::new("down-broken");
    let key = stack(&sb);
    std::fs::write(sb.project().join("doze.hcl"), "stack = \n").unwrap();
    let (pid, reaper) = stand_in(&key, true);
    let ran = run(&sb, &["down"]);
    if ran.code != 0 {
        let _ = doze_os::process::kill(pid);
    }
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert_eq!(reaper.join().unwrap().signal(), Some(15));
    assert!(ran.stdout.contains("doze stopped"), "{}", ran.stdout);
    assert!(
        ran.stderr.contains("doze.hcl does not load ("),
        "{}",
        ran.stderr
    );
    assert!(
        doze_projects::load(key.dir()).unwrap().is_none(),
        "remembered from a broken config"
    );
}
