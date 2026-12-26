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

use doze_control::{Error, Op, ShareAnswer, ShareAsk, ShareProject};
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
        Home(setup::prepare(&[]).0)
    }

    /// This doze, kept from the machine's names and from its containers engine.
    fn exe(&self) -> PathBuf {
        let exe = self.0.root.join("doze.sh");
        let run = self.0.root.join("run");
        let script = format!(
            "#!/bin/sh\nexport DOZE_ZONE=off DOZE_CONTAINERS_RUN='{}' HOME='{}'\nexec '{}' \"$@\"\n",
            run.display(),
            self.0.home().display(),
            fixture::program::BUILT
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

    /// Asks it for its status, as what may not be asked twice; the daemon that runs then.
    fn ask(&self, exe: PathBuf) -> Option<u32> {
        let version = env!("CARGO_PKG_VERSION");
        doze_daemon::share::ask_daemon(&self.0.home(), exe, version, false, |c| {
            c.snapshot().map(drop)
        })
        .unwrap();
        self.pid()
    }

    /// `project` uses `db`, reached at `port` from now on: asked as what may not be asked twice.
    fn join(&self, exe: &std::path::Path, project: &str, port: u16) -> Result<ShareAnswer, Error> {
        let dir = self.0.root.join(project);
        std::fs::create_dir_all(&dir).unwrap();
        let ask = ShareAsk {
            project: ShareProject {
                name: project.to_owned(),
                dir: dir.to_string_lossy().into_owned(),
            },
            name: "db".to_owned(),
            settings: serde_json::json!({
                "port": port,
                "container": {"image": "echo:1", "port": port},
            }),
            no_names: true,
            ..ShareAsk::default()
        };
        let (home, version) = (self.0.home(), env!("CARGO_PKG_VERSION"));
        doze_daemon::share::ask_daemon(&home, exe.to_path_buf(), version, false, |c| {
            c.share_ask(Op::ShareJoin, ask.clone())
        })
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

/// Projects ask all the while one daemon after another is told to stop. None is cut off in the middle, also not one that
/// may not be asked twice, and what each was told is so with the last daemon.
#[test]
fn what_is_asked_while_it_is_told_to_stop_is_done_by_it_or_by_the_next() {
    let home = Home::new();
    let exe = home.exe();
    home.ask(exe.clone()).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .unwrap()
        .port();
    let stops = std::sync::atomic::AtomicU32::new(0);
    let ended = || stops.load(std::sync::atomic::Ordering::SeqCst) >= 6;
    let told: Vec<String> = std::thread::scope(|s| {
        let asking: Vec<_> = (0..4)
            .map(|t| {
                let (home, exe, ended) = (&home, &exe, &ended);
                s.spawn(move || {
                    let mut told = Vec::new();
                    for n in 0.. {
                        if ended() {
                            break;
                        }
                        let project = format!("p{t}-{n}");
                        home.join(exe, &project, port)
                            .unwrap_or_else(|e| panic!("{project}: {e}"));
                        told.push(project);
                        std::thread::sleep(std::time::Duration::from_millis(50 + 7 * t));
                    }
                    told
                })
            })
            .collect();
        while !ended()
            && !asking
                .iter()
                .any(std::thread::ScopedJoinHandle::is_finished)
        {
            std::thread::sleep(std::time::Duration::from_millis(400));
            if let Some(pid) = home.pid() {
                let _ = doze_os::process::terminate(pid);
                stops.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
        asking.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    let version = env!("CARGO_PKG_VERSION");
    let now = doze_daemon::share::ask_daemon(&home.0.home(), exe.clone(), version, false, |c| {
        c.snapshot()
    });
    let views = now.unwrap().instances;
    let users: Vec<&str> = views[0].used_by.iter().map(|p| p.name.as_str()).collect();
    assert!(told.len() > 6);
    for project in &told {
        assert!(users.contains(&project.as_str()), "{project} was forgotten");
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

/// Whoever starts it, it has nothing of their shell but what it needs. This test has cargo's variables.
#[test]
fn it_has_no_environment_of_the_project_that_started_it() {
    let home = Home::new();
    let exe = home.exe();
    let seen = home.0.root.join("env.txt");
    let script = std::fs::read_to_string(&exe).unwrap();
    let script = script.replace("export ", &format!("env > '{}'\nexport ", seen.display()));
    std::fs::write(&exe, script).unwrap();
    assert!(std::env::var_os("CARGO_PKG_NAME").is_some());
    home.ask(exe).unwrap();
    let has = std::fs::read_to_string(&seen).unwrap();
    let names: Vec<&str> = has
        .lines()
        .filter_map(|l| Some(l.split_once('=')?.0))
        .collect();
    assert!(
        names.contains(&"DOZE_HOME") && names.contains(&"PATH"),
        "{names:?}"
    );
    assert!(names.contains(&"DOZE_UNDER_TEST"), "{names:?}");
    let cargo: Vec<_> = names.iter().filter(|n| n.starts_with("CARGO")).collect();
    assert!(cargo.is_empty(), "{cargo:?}");
}

#[test]
fn one_that_cannot_be_started_is_said() {
    let home = Home::new();
    let gone = home.0.root.join("nothing");
    let answer = doze_daemon::share::ask_daemon(&home.0.home(), gone, "0.0.0", false, |_| Ok(()));
    let why = answer.unwrap_err().to_string();
    assert!(why.contains("did not start"), "{why}");
}
