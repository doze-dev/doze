//! A daemon that does not react any more (it was suspended with SIGSTOP), and a stack lock that somebody keeps: `down --now`
//! ends all the same, kills nobody but the process that is proven to be the daemon, and stops what that one ran.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use doze_daemon::ctl::{Holder, RunDir, StackLock, Waited};
use doze_projects::StackKey;
use std::process::Command;
use std::time::{Duration, Instant};

/// A stack whose app writes its pid to `pid`, with its daemon running; both are killed at the end of a test that failed.
struct Runs {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
    key: StackKey,
    daemon: u32,
}

impl Drop for Runs {
    fn drop(&mut self) {
        for pid in [Some(self.daemon), self.app()].into_iter().flatten() {
            if doze_os::process::alive(pid) {
                let _ = doze_os::process::kill(pid);
            }
        }
    }
}

impl Runs {
    fn new() -> Option<Runs> {
        if !setup::sockets() {
            return None;
        }
        let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
        host.daemon_exe = Some(sb.program());
        let pid = sb.root.join("pid");
        let hcl = format!(
            "stack = \"shop\"\nhome = \"{}\"\n\napp \"web\" {{\n  run = \"echo $$ > {}; exec sleep 600\"\n}}\n",
            sb.home().display(),
            pid.display(),
        );
        std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
        let key = StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
        let up = fixture::run(&sb, &host, Terminals::default(), false, &["up"]);
        assert_eq!(up.code, 0, "{}", up.stderr);
        let daemon = doze_projects::daemon_pid(&key).unwrap().pid;
        let runs = Runs {
            sb,
            host,
            key,
            daemon,
        };
        let from = Instant::now();
        while runs.app().is_none() {
            assert!(from.elapsed() < Duration::from_secs(10), "no app");
            std::thread::sleep(Duration::from_millis(20));
        }
        Some(runs)
    }

    fn app(&self) -> Option<u32> {
        let said = std::fs::read_to_string(self.sb.root.join("pid")).ok()?;
        said.trim().parse().ok()
    }

    fn doze(&self, args: &[&str]) -> (fixture::Ran, Duration) {
        let from = Instant::now();
        let ran = fixture::run(&self.sb, &self.host, Terminals::default(), false, args);
        (ran, from.elapsed())
    }
}

fn signal(pid: u32, name: &str) {
    let done = Command::new("kill").args([name, &pid.to_string()]).status();
    assert!(done.unwrap().success());
}

#[test]
fn a_daemon_that_does_not_react_is_ended_by_down_now() {
    let Some(r) = Runs::new() else { return };
    let app = r.app().unwrap();
    signal(r.daemon, "-STOP");
    let (status, _) = r.doze(&["status"]);
    let (down, took) = r.doze(&["down", "--now"]);
    let said = format!("doze runs (pid {}) but does not answer", r.daemon);
    assert!(
        status.stderr.contains(&said) && status.stderr.contains("doze down --now"),
        "{}",
        status.stderr
    );
    // What it costs is said before it is done, by both, though nobody knows what runs.
    let costs = "unsaved data may be lost";
    assert!(status.stderr.contains(costs), "{}", status.stderr);
    let costs = "what it had not saved yet may be lost";
    assert!(down.stderr.contains(costs), "{}", down.stderr);
    // And nobody is told to run what they are running.
    let again = down.stderr.contains("doze down --now ends it");
    assert!(!again, "{}", down.stderr);
    assert_eq!(down.code, 0, "{}", down.stderr);
    assert!(took < Duration::from_secs(40), "{took:?}: {}", down.stderr);
    assert!(
        down.stderr.contains("is killed (SIGKILL)"),
        "{}",
        down.stderr
    );
    assert!(!doze_os::process::alive(r.daemon) && !doze_os::process::alive(app));
    assert!(!r.key.socket().exists() && !r.key.pid_file().exists());
}

/// The project's folder is gone (a disk that was taken away), and its daemon hangs: what doze wrote down is enough.
#[test]
fn a_daemon_is_ended_without_the_folder_of_its_project() {
    let Some(r) = Runs::new() else { return };
    let app = r.app().unwrap();
    let was = r.sb.project();
    let at = was.display().to_string();
    std::fs::rename(&was, was.with_extension("away")).unwrap();
    signal(r.daemon, "-STOP");
    let (down, took) = r.doze(&["down", "--now", "-c", &at]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    assert!(took < Duration::from_secs(40), "{took:?}: {}", down.stderr);
    assert!(
        down.stderr.contains("by what doze wrote down"),
        "{}",
        down.stderr
    );
    assert!(!doze_os::process::alive(r.daemon) && !doze_os::process::alive(app));
}

/// Whoever holds the lock is named with how long that has gone on, and `--now` does not wait for it for ever.
#[test]
fn a_lock_that_somebody_keeps_is_named_and_does_not_stop_down_now() {
    let Some(r) = Runs::new() else { return };
    let run = RunDir::of(r.key.dir());
    let _kept = StackLock::take(&run).unwrap();
    let (down, took) = r.doze(&["down", "--now"]);
    assert_eq!(down.code, 0, "{}", down.stderr);
    assert!(took < Duration::from_secs(20), "{took:?}: {}", down.stderr);
    let who = format!(
        "waiting for doze (pid {}) on this stack…",
        std::process::id()
    );
    assert!(down.stderr.contains(&who), "{}", down.stderr);
    assert!(
        down.stderr.contains("--now goes on without"),
        "{}",
        down.stderr
    );
    assert!(!doze_os::process::alive(r.daemon));
}

/// The lock names a process that had the pid before: whoever has it now is a stranger.
#[test]
fn a_process_that_is_not_proven_to_be_the_daemon_is_not_killed() {
    let sb = fixture::Sandbox::new("frozen-stranger");
    let key = StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
    std::fs::create_dir_all(key.run_dir()).unwrap();
    let mut stranger = Command::new("sleep").arg("30").spawn().unwrap();
    let lock = std::fs::File::create(key.run_dir().join("doze.daemon.lock")).unwrap();
    lock.lock().unwrap();
    for said in [
        format!("{} 1.1\n", stranger.id()),
        format!("{}\n", stranger.id()),
    ] {
        std::fs::write(key.run_dir().join("doze.daemon.lock"), said).unwrap();
        std::fs::write(key.pid_file(), format!("{}\n", stranger.id())).unwrap();
        let why = doze_daemon::state_folder::kill(key.dir(), stranger.id()).unwrap_err();
        assert!(why.contains("could not be proven"), "{why}");
        assert!(stranger.try_wait().unwrap().is_none());
    }
    // It does not go on by itself, and a person who waits for it is told.
    signal(stranger.id(), "-STOP");
    let pid = stranger.id();
    let waited = |so_far| Waited {
        holder: Some(Holder {
            pid,
            command: "doze up".into(),
        }),
        so_far: Duration::from_secs(so_far),
    };
    let from = Instant::now();
    while !doze_os::identity::stopped(stranger.id()) && from.elapsed().as_secs() < 5 {
        std::thread::sleep(Duration::from_millis(10));
    }
    let said = waited(10).to_string();
    stranger.kill().unwrap();
    stranger.wait().unwrap();
    assert!(said.contains(", 10s so far; it is suspended"), "{said}");
    assert_eq!(
        waited(0).to_string(),
        format!("waiting for doze up (pid {pid}) on this stack")
    );
}
