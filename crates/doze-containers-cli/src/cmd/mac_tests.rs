//! `install`, `install --previous` and `uninstall` on a Mac, carried out against a stand-in for launchd (it holds
//! the jobs bootstrapped, refuses what launchd refuses, and reads the job's file) in a temporary home: nothing here
//! touches launchd or the person's folders.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use super::super::engine_set::tests::{Dir, make_set, make_set_with};
use crate::{Host, Invocation, Io, Terminals};
use doze_containers_client::fake::FakeEngine;
use doze_containers_client::launchd::{DAEMON_BEFORE, LABEL, agent_file};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// launchd as far as `install` asks it, and `id -u`.
struct Stand {
    user_home: PathBuf,
    tmp: PathBuf,
    /// Loaded jobs: label → the plist they were bootstrapped from, as it was then.
    loaded: RefCell<BTreeMap<String, String>>,
    calls: RefCell<Vec<String>>,
    /// The Mac `.doze` names are set up on, for the tests of them; none: they are not this program's.
    names: Option<names::Stand>,
    /// `DOZE_CONTAINERS_ASSETS`: the set this program carries, as Homebrew's libexec would.
    assets: RefCell<Option<String>>,
}

impl Host for Stand {
    fn var(&self, name: &str) -> Option<String> {
        match name {
            "HOME" => Some(self.user_home.display().to_string()),
            "TMPDIR" => Some(self.tmp.display().to_string()),
            "DOZE_CONTAINERS_ASSETS" => self.assets.borrow().clone(),
            _ => None,
        }
    }
    fn person_home(&self) -> Option<PathBuf> {
        Some(self.user_home.join(".doze"))
    }
    fn system_file(&self, path: &str) -> PathBuf {
        match &self.names {
            Some(n) => n.root.join(path.trim_start_matches('/')),
            // Nothing of what this Mac has.
            None => self.tmp.join("machine").join(path.trim_start_matches('/')),
        }
    }
    fn names_here(&self, home: &Path) -> doze_containers_view::Here {
        self.names
            .as_ref()
            .map_or_else(Default::default, |n| n.here(home))
    }
    fn names_machine(&self, home: &Path) -> Option<doze_doctor::Machine> {
        self.names.as_ref().map(|n| n.machine(home))
    }
    fn names_plan(
        &self,
        plan: &doze_names::setup::Plan,
        what: &str,
    ) -> Result<(), doze_names::setup::Refused> {
        self.names
            .as_ref()
            .unwrap()
            .run(&self.user_home.join(".doze"), plan, what)
    }
    fn names_repair(&self, verb: doze_names::fixd::Verb) -> doze_names::fixd_client::Asked {
        self.names.as_ref().unwrap().repair(verb)
    }
    fn names_settle(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }
    fn ask(&self) -> Option<bool> {
        self.names.as_ref()?.answer()
    }
    fn output(&self, program: &Path, args: &[String]) -> std::io::Result<(i32, Vec<u8>)> {
        let words: Vec<&str> = args.iter().map(String::as_str).collect();
        let program = program.display().to_string();
        if program == "launchctl" && words[0] != "print" {
            self.calls.borrow_mut().push(words.join(" "));
        }
        let mut loaded = self.loaded.borrow_mut();
        let label = |target: &str| target.rsplit('/').next().unwrap().to_owned();
        Ok(match (program.as_str(), words.as_slice()) {
            ("id", ["-u"]) => (0, b"501\n".to_vec()),
            ("xattr", _) => (0, Vec::new()),
            ("launchctl", ["print", target]) => (
                if loaded.contains_key(&label(target)) {
                    0
                } else {
                    113
                },
                Vec::new(),
            ),
            ("launchctl", ["bootout", target]) => match loaded.remove(&label(target)) {
                Some(_) => (0, Vec::new()),
                None => (3, b"Boot-out failed: 3: No such process".to_vec()),
            },
            ("launchctl", ["bootstrap", "gui/501", plist]) => {
                let name = Path::new(plist)
                    .file_stem()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                match loaded.entry(name) {
                    std::collections::btree_map::Entry::Occupied(_) => {
                        (5, b"Bootstrap failed: 5: Input/output error".to_vec())
                    }
                    std::collections::btree_map::Entry::Vacant(v) => {
                        let text =
                            std::fs::read_to_string(plist).expect("launchd reads the job's file");
                        // launchd makes the socket (a file stands for it here) and leaves it at bootout.
                        let socket = text
                            .split_once("<key>SockPathName</key>")
                            .and_then(|(_, r)| r.split_once("<string>"))
                            .and_then(|(_, r)| r.split_once("</string>"))
                            .map(|(s, _)| PathBuf::from(s))
                            .unwrap();
                        std::fs::write(socket, "").unwrap();
                        v.insert(text);
                        (0, Vec::new())
                    }
                }
            }
            _ => panic!("not asked of a Mac here: {program} {words:?}"),
        })
    }
}

/// A short folder under /tmp for the run directory: a Unix socket's path has at most 103 bytes, and the per-user
/// temporary folder on a Mac is long.
struct Short(PathBuf);

impl Short {
    fn new(name: &str) -> Short {
        static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = PathBuf::from(format!("/tmp/dzm-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Short(dir)
    }
}

impl Drop for Short {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Mac {
    _dir: Dir,
    _tmp: Short,
    stand: Stand,
    home: PathBuf,
    sets: PathBuf,
}

impl Mac {
    fn new(name: &str) -> Mac {
        let dir = Dir::new(name);
        let user_home = dir.0.join("u");
        let short = Short::new(name);
        let tmp = short.0.clone();
        Mac {
            home: user_home.join(".doze"),
            sets: dir.0.join("sets"),
            stand: Stand {
                user_home,
                tmp,
                loaded: RefCell::default(),
                calls: RefCell::default(),
                assets: RefCell::default(),
                names: None,
            },
            _dir: dir,
            _tmp: short,
        }
    }

    fn set(&self, version: &str, commit: &str) -> PathBuf {
        let dir = self.sets.join(format!("{version}-{commit}"));
        make_set(&dir, version, commit, false, commit);
        dir
    }

    /// A set from when the daemon had its name before.
    fn set_before(&self, version: &str, commit: &str) -> PathBuf {
        let dir = self.sets.join(format!("{version}-{commit}"));
        make_set_with(DAEMON_BEFORE, &dir, version, commit, false, commit);
        dir
    }

    /// The daemon the job runs, by its file's name; it is there.
    fn daemon(&self) -> String {
        let program = super::program_of(&self.plist().unwrap()).unwrap();
        assert!(program.is_file(), "{}", program.display());
        program.file_name().unwrap().to_string_lossy().into_owned()
    }

    fn dzc(&self, args: &[&str]) -> (u8, String, String) {
        self.typed(&Invocation::dzc(), args)
    }

    fn typed(&self, inv: &Invocation, args: &[&str]) -> (u8, String, String) {
        self.at(Terminals::default(), inv, args)
    }

    fn at(&self, term: Terminals, inv: &Invocation, args: &[&str]) -> (u8, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut io = Io {
            host: &self.stand,
            out: &mut out,
            err: &mut err,
            term,
            home: self.home.clone(),
            version: "0.1.0",
        };
        let argv = std::iter::once("dzc")
            .chain(args.iter().copied())
            .map(Into::into)
            .collect();
        let code = crate::main(argv, inv, &mut io);
        (
            code,
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        )
    }

    fn install(&self, set: &Path) -> (u8, String, String) {
        self.dzc(&["install", "--from", &set.display().to_string()])
    }

    fn plist(&self) -> Option<String> {
        std::fs::read_to_string(agent_file(&self.stand.user_home, LABEL)).ok()
    }

    /// The copy the job runs, by its folder's name.
    fn running(&self) -> Option<String> {
        let program = super::program_of(&self.plist()?)?;
        Some(
            program
                .parent()?
                .file_name()?
                .to_string_lossy()
                .into_owned(),
        )
    }

    fn copies(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.home.join("containers/engine"))
            .map(|d| {
                d.flatten()
                    .filter(|e| e.path().is_dir())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    fn run_dir(&self) -> PathBuf {
        let job = super::Job::engine(
            &self.home,
            &self.stand.user_home,
            &self.stand.tmp,
            Path::new("/"),
        );
        job.run_dir()
    }

    fn calls(&self) -> Vec<String> {
        self.stand.calls.borrow_mut().drain(..).collect()
    }
}

#[test]
fn a_first_install_copies_the_set_and_bootstraps_the_job_once() {
    let mac = Mac::new("first");
    let set = mac.set("0.3.0", "aaaaaaaaaaaaaaaa");
    let (code, out, err) = mac.install(&set);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("installed the containers engine 0.3.0 (aaaaaaaaaaaa)"),
        "{out}"
    );
    assert!(out.contains("dzc shell-init"), "{out}");
    assert_eq!(mac.running().as_deref(), Some("0.3.0-aaaaaaaaaaaa"));
    assert_eq!(mac.copies(), ["0.3.0-aaaaaaaaaaaa"]);
    assert_eq!(
        mac.calls(),
        [format!(
            "bootstrap gui/501 {}",
            agent_file(&mac.stand.user_home, LABEL).display()
        )]
    );
    assert_eq!(
        std::fs::read_link(mac.run_dir().join("docker.sock")).unwrap(),
        Path::new("engine.sock")
    );
    // The same again: nothing to do, launchd not asked.
    let (code, out, _) = mac.install(&set);
    assert_eq!(code, 0);
    assert!(
        out.contains("the containers engine 0.3.0 (aaaaaaaaaaaa) is installed"),
        "{out}"
    );
    assert_eq!(mac.calls(), Vec::<String>::new());
}

#[test]
fn a_newer_set_switches_keeps_one_back_and_an_older_one_never_replaces_it() {
    let mac = Mac::new("newer");
    let (r1, r2, r3) = (
        mac.set("0.1.0", "1111111111111111"),
        mac.set("0.2.0", "2222222222222222"),
        mac.set("0.3.0", "3333333333333333"),
    );
    assert_eq!(mac.install(&r1).0, 0);
    let (code, out, _) = mac.install(&r2);
    assert_eq!(code, 0);
    assert!(
        out.contains(
            "switched the containers engine to 0.2.0 (222222222222), from 0.1.0 (111111111111)"
        ),
        "{out}"
    );
    assert!(out.contains("dzc install --previous"), "{out}");
    assert_eq!(mac.install(&r3).0, 0);
    assert_eq!(mac.running().as_deref(), Some("0.3.0-333333333333"));
    assert_eq!(
        mac.copies(),
        ["0.2.0-222222222222", "0.3.0-333333333333"],
        "one step back, no more"
    );
    mac.calls();

    let (code, out, _) = mac.install(&r1);
    assert_eq!(code, 0);
    assert!(out.contains("kept the containers engine 0.3.0"), "{out}");
    assert!(out.contains("never replaced by an older one"), "{out}");
    assert_eq!(mac.running().as_deref(), Some("0.3.0-333333333333"));
    assert_eq!(mac.calls(), Vec::<String>::new());

    let (code, out, _) = mac.dzc(&["install", "--previous"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("went back to the containers engine 0.2.0 (222222222222), from 0.3.0"),
        "{out}"
    );
    assert_eq!(mac.running().as_deref(), Some("0.2.0-222222222222"));
    let label = format!("gui/501/{LABEL}");
    let plist = agent_file(&mac.stand.user_home, LABEL)
        .display()
        .to_string();
    assert_eq!(
        mac.calls(),
        [
            format!("bootout {label}"),
            format!("bootstrap gui/501 {plist}")
        ]
    );
    // Forward again is install.
    assert_eq!(mac.install(&r3).0, 0);
    assert_eq!(mac.running().as_deref(), Some("0.3.0-333333333333"));
}

/// The daemon's name changed with an engine: the job goes from the one to the other, back and forward again, and is one
/// job all along. A command in between finds nothing to put right.
#[test]
fn an_upgrade_over_the_daemons_new_name_and_back_points_the_job_at_a_daemon_that_is_there() {
    let mac = Mac::new("name");
    let (old, new) = (
        mac.set_before("0.1.10", "1111111111111111"),
        mac.set("0.1.11", "2222222222222222"),
    );
    assert_eq!(mac.install(&old).0, 0);
    assert_eq!(mac.daemon(), "doze-containersd");
    for _ in 0..2 {
        mac.calls();
        assert_eq!(mac.install(&new).0, 0);
        assert_eq!(mac.daemon(), "doze-containerd");
        assert_eq!(mac.calls().len(), 2, "one bootout, one bootstrap");
        assert_eq!(mac.stand.loaded.borrow().len(), 1);
        mac.dzc(&["env"]);
        assert_eq!(mac.calls(), Vec::<String>::new(), "nothing to repair");
        assert_eq!(mac.dzc(&["install", "--previous"]).0, 0);
        assert_eq!(mac.daemon(), "doze-containersd");
    }
}

#[test]
fn with_containers_running_a_newer_engine_waits_and_stop_switches_to_it() {
    let mac = Mac::new("busy");
    let (r1, r2) = (
        mac.set("0.1.0", "1111111111111111"),
        mac.set("0.2.0", "2222222222222222"),
    );
    assert_eq!(mac.install(&r1).0, 0);
    let busy = r#"{"hello": {"proto": 1, "version": "0.1.0"}}
{"on": "engine.stop", "when": {"force": null}, "frames": [{"err": {"code": "conflict", "message": "1 container is running"}}], "repeat": true}
{"on": "container.list", "frames": [{"ok": {"containers": [{"id": "ab", "name": "web", "image": "nginx", "phase": "running", "created_ms": 1, "request": {}, "started_ms": 2}]}}], "repeat": true}
{"on": "engine.status", "frames": [{"ok": {"engine": {"vm": "awake", "footprint_bytes": 0, "running": 1, "version": "0.1.0", "wakes_in_ms": 410, "since_ms": 1}}}], "repeat": true}
"#;
    let engine = FakeEngine::start(&mac.run_dir(), busy).unwrap();
    let (code, out, err) = mac.install(&r2);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("0.2.0 (222222222222) is ready: 1 container is running"),
        "{out}"
    );
    assert!(
        out.contains("dzc sleep --force, then dzc install, then dzc start NAME"),
        "{out}"
    );
    assert_eq!(
        mac.running().as_deref(),
        Some("0.1.0-111111111111"),
        "the engine in use stays"
    );
    assert_eq!(mac.copies(), ["0.1.0-111111111111", "0.2.0-222222222222"]);
    let (code, out, _) = mac.dzc(&["install", "--previous"]);
    assert_eq!(code, 1, "{out}");
    drop(engine);

    // The containers stopped (the engine no longer answers): the next install switches.
    let (code, out, _) = mac.install(&r2);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("switched the containers engine to 0.2.0"),
        "{out}"
    );
    assert_eq!(mac.running().as_deref(), Some("0.2.0-222222222222"));
}

#[test]
fn an_engine_started_by_hand_is_not_doubled() {
    let mac = Mac::new("hand");
    let set = mac.set("0.1.0", "1111111111111111");
    let hello = "{\"hello\": {\"proto\": 1, \"version\": \"0.1.0\"}}\n";
    let engine = FakeEngine::start(&mac.run_dir(), hello).unwrap();
    let (code, _, err) = mac.install(&set);
    assert_eq!(code, 10, "{err}");
    assert!(err.contains("an engine started by hand answers"), "{err}");
    // Not `sleep`: the engine would go on answering at the socket.
    assert!(
        err.contains("dzc engine stop, then dzc install, then dzc start NAME"),
        "{err}"
    );
    assert!(mac.plist().is_none());
    assert_eq!(mac.calls(), Vec::<String>::new());
    drop(engine);
}

#[test]
fn a_stale_job_is_put_right_by_the_next_command_and_uninstall_leaves_the_data() {
    let mac = Mac::new("repair");
    let set = mac.set("0.1.0", "1111111111111111");
    assert_eq!(mac.install(&set).0, 0);
    std::fs::remove_file(mac.run_dir().join("docker.sock")).unwrap();
    mac.calls();
    let (_, _, err) = mac.dzc(&["status"]);
    assert!(
        err.contains("launchd job was out of date and was put right"),
        "{err}"
    );
    assert!(mac.run_dir().join("docker.sock").is_symlink());
    let data = mac.home.join("containers/data");
    std::fs::create_dir_all(&data).unwrap();

    let (code, out, err) = mac.dzc(&["uninstall"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("removed the containers engine; its data stays in"),
        "{out}"
    );
    assert!(mac.plist().is_none());
    assert!(mac.stand.loaded.borrow().is_empty());
    assert!(mac.copies().is_empty());
    assert!(data.is_dir());
    assert!(!mac.run_dir().join("docker.sock").exists());
    let (code, _, err) = mac.dzc(&["uninstall"]);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("already uninstalled"), "{err}");
    // A home where nothing was ever installed: not installed.
    let fresh = Mac::new("never");
    let (code, _, err) = fresh.dzc(&["uninstall"]);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("not installed for this Doze home"), "{err}");
}

#[test]
fn a_dry_run_shows_the_plan_and_the_plist_and_changes_nothing() {
    let mac = Mac::new("dry");
    let set = mac.set("0.1.0", "1111111111111111");
    let (code, out, _) = mac.dzc(&["install", "--dry-run", "--from", &set.display().to_string()]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("would install the containers engine 0.1.0 (111111111111)"),
        "{out}"
    );
    assert!(out.contains("launchctl bootstrap gui/501"), "{out}");
    assert!(out.contains("<key>Sockets</key>"), "{out}");
    assert!(mac.plist().is_none());
    assert!(mac.copies().is_empty());
    assert_eq!(mac.calls(), Vec::<String>::new());
    // Not even a folder with a lock in it.
    assert!(!mac.home.join("containers").exists());
}

#[test]
fn the_program_is_read_back_from_a_plist_with_markup_in_its_path() {
    let job = super::Job::engine(
        Path::new("/U/R&D <x>/.doze"),
        Path::new("/U"),
        Path::new("/t"),
        Path::new("/U/R&D <x>/.doze/containers/engine/0.1.0-a"),
    );
    assert_eq!(
        super::program_of(&job.plist()).unwrap(),
        Path::new("/U/R&D <x>/.doze/containers/engine/0.1.0-a/doze-containerd")
    );
}

#[path = "mac_first_tests.rs"]
mod first;

#[path = "mac_gone_tests.rs"]
mod gone;

#[path = "mac_names_tests.rs"]
mod names;
