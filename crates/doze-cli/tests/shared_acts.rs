//! `doze containers …` of a shared container while its daemon does not run: it ends by itself when nobody uses them. A
//! question is answered from the record and starts nothing; what is done starts the daemon. A real one, in a doze home of
//! its own; no containers engine is there.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

#[path = "support/fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;

use std::process::Command;
use std::time::Duration;

/// A project that uses `db`, whose container it shares, in a doze home of its own.
struct Home(fixture::Sandbox);

impl Drop for Home {
    fn drop(&mut self) {
        let market = doze_projects::StackKey::for_config(&self.0.home(), &self.config());
        for key in [market, doze_projects::shared::key(&self.0.home())] {
            if let Some(p) = doze_projects::daemon_pid(&key).filter(|p| p.alive) {
                let _ = doze_os::process::terminate(p.pid);
            }
        }
    }
}

impl Home {
    /// One whose project has been up and is down again; the daemon of the shared containers runs.
    fn used() -> Home {
        let home = Home(setup::prepare(&[]).0);
        let free = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let hcl = format!(
            "stack = \"market\"\n\napp \"web\" {{\n  run = \"exec sleep 600\"\n}}\n\ncontainer \"db\" {{\n  image  = \"postgres:18\"\n  port   = {port}\n  shared = true\n}}\n"
        );
        std::fs::write(home.config(), hcl).unwrap();
        home.ok(&["up", "web"]);
        home.ok(&["down"]);
        assert!(home.pid().is_some(), "a project's down leaves it");
        home
    }

    fn config(&self) -> std::path::PathBuf {
        self.0.project().join("doze.hcl")
    }

    fn doze(&self, args: &[&str]) -> (Option<i32>, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_doze"))
            .args(args)
            .current_dir(self.0.project())
            .env("DOZE_HOME", self.0.home())
            .env("DOZE_CONTAINERS_RUN", self.0.root.join("run"))
            .env("DOZE_ZONE", "off")
            .env("DOZE_NO_UPDATE_NOTIFIER", "1")
            .env_remove("CI")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].concat();
        (
            out.status.code(),
            String::from_utf8_lossy(&text).into_owned(),
        )
    }

    fn ok(&self, args: &[&str]) -> String {
        let (code, text) = self.doze(args);
        assert_eq!(code, Some(0), "doze {args:?}\n{text}");
        text
    }

    /// The daemon of the shared containers.
    fn pid(&self) -> Option<u32> {
        let key = doze_projects::shared::key(&self.0.home());
        let pid = doze_projects::daemon_pid(&key).filter(|p| p.alive)?;
        Some(pid.pid)
    }

    /// Ends it: as it does by itself, or (`crash`) with no time to put anything away.
    fn end(&self, crash: bool) {
        let pid = self.pid().unwrap();
        if crash {
            let killed = Command::new("kill").args(["-9", &pid.to_string()]).status();
            assert!(killed.unwrap().success());
        } else {
            doze_os::process::terminate(pid).unwrap();
        }
        for _ in 0..200 {
            if self.pid().is_none() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("it did not end");
    }
}

#[test]
fn a_question_starts_nothing_and_what_is_done_starts_it() {
    if !setup::sockets() {
        return;
    }
    let home = Home::used();
    home.end(false);
    // It ended in order, so all of them sleep: nothing is to be done, and nothing is started for it.
    let said = home.ok(&["containers", "sleep", "postgres-18"]);
    assert!(said.contains("postgres-18 is asleep already"), "{said}");
    let (code, said) = home.doze(&["containers", "rm", "postgres-18", "-y"]);
    assert_ne!(code, Some(0));
    assert!(
        said.contains("postgres-18 is not deleted: market uses it"),
        "{said}"
    );
    home.doze(&["containers", "-a"]);
    home.ok(&["status"]);
    home.ok(&["why", "db"]);
    assert_eq!(home.pid(), None, "a question started it");
    // Off is on the record, for whichever daemon is next.
    let said = home.ok(&["containers", "off", "postgres-18", "-y"]);
    assert!(said.contains("postgres-18 is off"), "{said}");
    assert!(home.pid().is_some());
    home.end(false);
    let status = home.ok(&["status", "--json"]);
    assert!(status.contains("\"word\": \"off\""), "{status}");
    let said = home.ok(&["containers", "on", "postgres-18"]);
    assert!(said.contains("postgres-18 is on"), "{said}");
}

/// After a crash a container may still be awake: nobody says it sleeps, and `sleep` asks a daemon that looks.
#[test]
fn after_a_crash_nothing_is_said_to_sleep() {
    if !setup::sockets() {
        return;
    }
    let home = Home::used();
    home.end(true);
    let engine = doze_containers_client::fake::FakeEngine::from_file(
        &home.0.root.join("run"),
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/engine/awake.ndjson"),
    )
    .unwrap();
    for (args, word) in [("containers", "ended unexpectedly"), ("status", "unknown")] {
        let (_, said) = home.doze(&[args]);
        assert!(said.contains(word), "{args}: {said}");
        let of_it = said
            .lines()
            .filter(|l| l.contains("postgres-18") || l.contains("postgres:18"));
        assert!(!of_it.collect::<String>().contains("asleep"), "{said}");
    }
    drop(engine);
    assert_eq!(home.pid(), None, "a question started it");
    home.doze(&["containers", "sleep", "postgres-18"]);
    assert!(home.pid().is_some(), "sleep did not ask it");
}
