//! The daemon of the shared containers, found or started for a command (`doze_daemon::share::ask_daemon`). A real one in a
//! doze home of its own; no containers engine is there.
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

use doze_control::Error;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

struct Home(fixture::Sandbox);

impl Drop for Home {
    fn drop(&mut self) {
        if let Some(pid) = self.pid() {
            let _ = doze_os::process::terminate(pid);
        }
    }
}

impl Home {
    fn new() -> Home {
        let home = Home(setup::prepare(&[]).0);
        setup::names_off(&home.0);
        home
    }

    /// This doze, kept from the machine's names and from its containers engine.
    fn exe(&self) -> PathBuf {
        let exe = self.0.root.join("doze.sh");
        let run = self.0.root.join("run");
        let script = format!(
            "#!/bin/sh\nexport DOZE_ZONE=off DOZE_CONTAINERS_RUN='{}'\nexec '{}' \"$@\"\n",
            run.display(),
            env!("CARGO_BIN_EXE_doze")
        );
        std::fs::write(&exe, script).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        exe
    }

    /// The daemon that runs.
    fn pid(&self) -> Option<u32> {
        let key = doze_projects::shared::key(&self.0.home());
        doze_projects::daemon_pid(&key)
            .filter(|p| p.alive)
            .map(|p| p.pid)
    }

    /// Asks it for its status, which is never refused; the daemon that runs then.
    fn ask(&self, exe: PathBuf) -> Option<u32> {
        let version = env!("CARGO_PKG_VERSION");
        // To read it twice does no harm, and one that ends may cut the connection before it answered.
        doze_daemon::share::ask_daemon(&self.0.home(), exe, version, true, |c| {
            c.snapshot().map(drop)
        })
        .unwrap();
        self.pid()
    }
}

#[test]
fn several_that_ask_at_once_get_one_daemon() {
    let home = Home::new();
    let exe = home.exe();
    let pids = std::thread::scope(|s| {
        let asking: Vec<_> = (0..4).map(|_| s.spawn(|| home.ask(exe.clone()))).collect();
        asking
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert!(
        pids[0].is_some() && pids.windows(2).all(|w| w[0] == w[1]),
        "{pids:?}"
    );
}

/// It was told to end, and what is asked meanwhile is answered by the next one, with no error to anybody.
#[test]
fn one_that_is_ending_is_waited_for() {
    let home = Home::new();
    let exe = home.exe();
    let first = home.ask(exe.clone()).unwrap();
    doze_os::process::terminate(first).unwrap();
    let since = std::time::Instant::now();
    // One that answered may be gone when it is looked at.
    while home.ask(exe.clone()).is_none_or(|pid| pid == first) {
        assert!(since.elapsed() < std::time::Duration::from_secs(60));
    }
}

/// It says that it ends, and did nothing: the same is asked of the next. What it did wrong is not asked twice.
#[test]
fn what_a_leaving_daemon_did_not_do_is_asked_again() {
    let home = Home::new();
    let version = env!("CARGO_PKG_VERSION");
    let ask = |code: &str| {
        let mut asked = 0;
        let answer =
            doze_daemon::share::ask_daemon(&home.0.home(), home.exe(), version, false, |_| {
                asked += 1;
                match asked {
                    1 => Err(Error::Daemon {
                        message: "no".into(),
                        code: code.into(),
                    }),
                    _ => Ok(()),
                }
            });
        (asked, answer.is_ok())
    };
    assert_eq!(ask(doze_control::fault::LEAVING), (2, true));
    assert_eq!(ask(doze_control::fault::IN_USE), (1, false));
}

#[test]
fn one_that_cannot_be_started_is_said() {
    let home = Home::new();
    let gone = home.0.root.join("nothing");
    let answer = doze_daemon::share::ask_daemon(&home.0.home(), gone, "0.0.0", false, |_| Ok(()));
    let why = answer.unwrap_err().to_string();
    assert!(why.contains("did not start"), "{why}");
}
