//! `doze up` while the project is still stopping: whoever stopped it may have pressed Ctrl-C, or closed the terminal, and
//! the daemon goes on until everything is down. It is waited for, that is said, and then the project starts.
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
use doze_projects::StackKey;
use std::path::PathBuf;
use std::time::{Duration, Instant};

struct Runs {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
    key: StackKey,
    /// Every daemon and app that a test saw, ended with it.
    seen: Vec<u32>,
}

impl Drop for Runs {
    fn drop(&mut self) {
        let now = doze_projects::daemon_pid(&self.key).map(|p| p.pid);
        for pid in self.seen.iter().copied().chain(now) {
            if doze_os::process::alive(pid) {
                let _ = doze_os::process::kill(pid);
            }
        }
    }
}

impl Runs {
    /// A project that runs, whose app takes four seconds to stop: longer than a new daemon waits for the lock of the old.
    fn new() -> Option<Runs> {
        Runs::beside("")
    }

    /// The same, with `more` in its doze.hcl, which is not started.
    fn beside(more: &str) -> Option<Runs> {
        if !setup::sockets() {
            return None;
        }
        let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
        host.daemon_exe = Some(sb.program());
        let hcl = format!(
            "stack = \"shop\"\nhome = \"{}\"\n\napp \"web\" {{\n  run = \"exec 2>/dev/null; trap 'sleep 4; echo saved >> {}; exit 0' TERM INT; echo $$ >> {}; while :; do (trap '' TERM INT; exec sleep 0.1); done\"\n}}\n{more}",
            sb.home().display(),
            sb.root.join("saved").display(),
            sb.root.join("pids").display(),
        );
        std::fs::write(sb.project().join("doze.hcl"), hcl).unwrap();
        let key = StackKey::for_config(&sb.home(), &sb.project().join("doze.hcl"));
        let mut runs = Runs {
            sb,
            host,
            key,
            seen: Vec::new(),
        };
        let up = runs.doze(&["up", "web"]);
        assert_eq!(up.code, 0, "{}", up.stderr);
        runs.seen.push(runs.daemon());
        runs.apps(1);
        Some(runs)
    }

    fn doze(&self, args: &[&str]) -> fixture::Ran {
        fixture::run(&self.sb, &self.host, Terminals::default(), false, args)
    }

    fn daemon(&self) -> u32 {
        doze_projects::daemon_pid(&self.key).unwrap().pid
    }

    /// Waits until the app was started `times` times.
    fn apps(&mut self, times: usize) {
        let from = Instant::now();
        loop {
            let all = std::fs::read_to_string(self.at("pids")).unwrap_or_default();
            let all: Vec<u32> = all.lines().filter_map(|l| l.parse().ok()).collect();
            if all.len() == times {
                self.seen.extend(all);
                return;
            }
            assert!(from.elapsed() < Duration::from_secs(10), "{all:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.sb.root.join(name)
    }

    /// Asks the daemon to stop, as a `doze down` that is gone since did.
    fn stops(&self) -> u32 {
        let pid = self.daemon();
        doze_daemon::stopping::ask(self.key.dir(), pid).unwrap();
        pid
    }
}

#[test]
fn up_waits_for_a_stop_and_then_starts() {
    let Some(mut r) = Runs::new() else { return };
    // The moment it is asked, and once it has shut its socket.
    for (times, later) in [(2, 0), (3, 1000)] {
        let old = r.stops();
        std::thread::sleep(Duration::from_millis(later));
        let up = r.doze(&["up"]);
        assert_eq!(up.code, 0, "{}{}", up.stdout, up.stderr);
        let said = "doze is stopping; waiting for ";
        assert!(up.stderr.contains(said), "{}", up.stderr);
        assert!(!up.stderr.contains("doze bug"), "{}", up.stderr);
        assert!(!doze_os::process::alive(old));
        let saved = std::fs::read_to_string(r.at("saved")).unwrap();
        assert_eq!(saved.lines().count(), times - 1, "it was cut short");
        r.seen.push(r.daemon());
        assert!(doze_os::process::alive(r.daemon()));
        r.apps(times);
    }
    // So does what starts the daemon beside `up`.
    let old = r.stops();
    let wake = r.doze(&["wake", "web"]);
    assert_eq!(wake.code, 0, "{}{}", wake.stdout, wake.stderr);
    assert!(!doze_os::process::alive(old));
}

/// The person changes their mind: the stop goes on, and nothing starts.
#[test]
fn ctrl_c_ends_the_wait() {
    let Some(r) = Runs::new() else { return };
    let old = r.stops();
    std::thread::sleep(Duration::from_millis(500));
    let mut up = fixture::program::doze(&r.sb.home());
    let up = up.arg("up").current_dir(r.sb.project());
    let mut up = up.stderr(std::process::Stdio::piped()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(1000));
    let from = Instant::now();
    let sent = std::process::Command::new("kill")
        .args(["-INT", &up.id().to_string()])
        .status();
    assert!(sent.unwrap().success());
    assert!(!up.wait().unwrap().success());
    assert!(
        from.elapsed() < Duration::from_secs(1),
        "{:?}",
        from.elapsed()
    );
    assert!(doze_os::process::alive(old), "the stop goes on by itself");
    let mut said = String::new();
    std::io::Read::read_to_string(&mut up.stderr.take().unwrap(), &mut said).unwrap();
    assert!(said.contains("doze is stopping; waiting for"), "{said}");
    while doze_os::process::alive(old) {
        assert!(from.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(doze_projects::daemon_pid(&r.key).is_none());
}

/// What was typed before the stop and is not done when it comes: the stop has won, and that is said with the way back.
#[test]
fn what_a_stop_crosses_says_so_and_starts_nothing() {
    for asked in [&["wake"][..], &["restart", "slow"]] {
        // One that takes longer to start than the stop takes to come.
        let slow = "\napp \"slow\" {\n  run = \"exec sleep 60\"\n  ready = exec(\"false\")\n  ready_timeout = \"60s\"\n}\n";
        let Some(mut r) = Runs::beside(slow) else {
            return;
        };
        let (dir, pid) = (r.key.dir().to_owned(), r.daemon());
        let stop = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1000));
            doze_daemon::stopping::ask(&dir, pid).unwrap();
        });
        let ran = r.doze(asked);
        stop.join().unwrap();
        let all = format!("{}{}", ran.stdout, ran.stderr);
        assert_ne!(ran.code, 0, "{asked:?}: {all}");
        assert!(all.contains("the project is being stopped"), "{all}");
        assert!(all.contains("doze up starts it again"), "{all}");
        for never in ["hung up", "shutting down", "doze down, then", "reset by"] {
            assert!(!all.contains(never), "{asked:?}: {all}");
        }
        // Once it is stopped, it stays so.
        let from = Instant::now();
        while doze_projects::daemon_pid(&r.key).is_some_and(|p| p.alive) {
            assert!(from.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(300));
        assert!(doze_projects::daemon_pid(&r.key).is_none(), "{asked:?}");
        r.apps(1);
    }
}
