//! A state folder that an older doze named another way, this project's and with its data, that cannot be moved now: nothing
//! starts the project empty beside it.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "support/fixture.rs"]
mod fixture;
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use doze_projects::{StackKey, legacy};
use std::fs::File;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Why the old folder stays where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stays {
    /// A doze has its lock.
    Locked,
    /// Something only looks, and does not end.
    Looked,
    /// A process that it recorded runs.
    Runs,
    /// The disk says no.
    Unmovable,
}

const ALL: [Stays; 4] = [Stays::Locked, Stays::Looked, Stays::Runs, Stays::Unmovable];

struct World {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
    /// As `-c` names it.
    project: PathBuf,
    old: StackKey,
    new: StackKey,
    lock: Option<File>,
    process: Option<Child>,
}

/// `kept`: a file of the app is among what it holds; else only what doze noted of a container.
fn world(kept: bool) -> World {
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let project = sb.project();
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"notes\" {{\n  run = \"sleep 600\"\n}}\n",
        sb.home().display()
    );
    std::fs::write(project.join("doze.hcl"), hcl).unwrap();
    // As `-c <folder>` hashed it: of the folder's parent.
    let slug = legacy::legacy_slugs(&project).pop().unwrap();
    let old = StackKey::new(sb.home().join("projects").join(slug));
    let new = StackKey::for_config(&sb.home(), &project);
    assert_ne!(old.dir(), new.dir());
    let block = old.dir().join("clusters/notes");
    std::fs::create_dir_all(&block).unwrap();
    let file = if kept { "mine" } else { "last-container.json" };
    std::fs::write(block.join(file), "{}").unwrap();
    std::fs::create_dir_all(old.run_dir()).unwrap();
    doze_projects::update(old.dir(), |p| {
        p.config = project.join("doze.hcl").to_string_lossy().into_owned();
        p.name = "shop".into();
    })
    .unwrap();
    World {
        sb,
        host,
        project,
        old,
        new,
        lock: None,
        process: None,
    }
}

impl World {
    fn stays(&mut self, why: Stays) {
        let run = self.old.run_dir();
        match why {
            Stays::Locked | Stays::Looked => {
                let lock = File::create(run.join("doze.daemon.lock")).unwrap();
                match why {
                    Stays::Locked => lock.lock().unwrap(),
                    _ => lock.lock_shared().unwrap(),
                }
                self.lock = Some(lock);
            }
            Stays::Runs => {
                let child = Command::new("sleep").arg("600").spawn().unwrap();
                let mark = doze_os::identity::mark(child.id()).unwrap();
                let pid = format!("{}\n1\nterm 8000\nmark {mark}\n", child.id());
                std::fs::write(run.join("backend-db.pid"), pid).unwrap();
                self.process = Some(child);
            }
            Stays::Unmovable => {
                // The new one is there, or not even a lock could be made.
                std::fs::create_dir_all(self.new.run_dir()).unwrap();
                self.writable(false);
            }
        }
    }

    fn writable(&self, yes: bool) {
        let mode = if yes { 0o755 } else { 0o555 };
        let all = self.sb.home().join("projects");
        std::fs::set_permissions(all, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn run(&self, args: &[&str]) -> fixture::Ran {
        let project = self.project.to_str().unwrap();
        self.at(&self.sb.root, &[&["-c", project], args].concat())
    }

    fn run_in_it(&self, args: &[&str]) -> fixture::Ran {
        self.at(&self.project, args)
    }

    fn at(&self, cwd: &Path, args: &[&str]) -> fixture::Ran {
        let nobody = Terminals::default();
        fixture::run_in(&self.sb, &self.host, nobody, false, cwd, args)
    }

    fn down(&self) {
        let down = self.run(&["down"]);
        assert_eq!(down.code, 0, "{}", down.stderr);
    }

    /// What the daemon says that refuses; one that starts after all is stopped.
    fn daemon(&self) -> String {
        let mut daemon = Command::new(self.sb.program())
            .args(["__daemon", "--config"])
            .arg(&self.project)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        for _ in 0..1000 {
            if daemon.try_wait().unwrap().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = daemon.kill();
        let out = daemon.wait_with_output().unwrap();
        String::from_utf8_lossy(&out.stderr).into_owned()
    }

    /// What kept the folder where it is ends.
    fn free(&mut self) {
        self.lock = None;
        self.writable(true);
        if let Some(mut child) = self.process.take() {
            child.kill().unwrap();
            child.wait().unwrap();
        }
    }

    fn holds(&self, key: &StackKey, kept: bool) -> bool {
        let file = if kept { "mine" } else { "last-container.json" };
        key.dir().join("clusters/notes").join(file).exists()
    }

    fn serves(&self) -> bool {
        doze_projects::daemon_pid(&self.new).is_some_and(|p| p.alive)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.writable(true);
        if let Some(p) = doze_projects::daemon_pid(&self.new).filter(|p| p.alive) {
            let _ = doze_os::process::terminate(p.pid);
        }
        if let Some(mut child) = self.process.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

const STARTS: [&[&str]; 5] = [
    &["up"],
    &["run", "--", "true"],
    &["wake", "notes"],
    // As the app starts one.
    &["--json", "-y", "up", "--last"],
    &["env"],
];

/// Whatever would start the stack refuses, with where the old folder is; and nothing is made in the new one.
#[test]
fn nothing_starts_beside_an_old_folder_that_stays() {
    if !setup::sockets() {
        return;
    }
    for kept in [true, false] {
        for why in ALL {
            let mut w = world(kept);
            w.stays(why);
            let old = w.old.dir().file_name().unwrap().to_str().unwrap();
            // A lock is waited for each time: not all of them.
            let (starts, both) = match why {
                Stays::Locked => (&STARTS[1..3], false),
                Stays::Looked => (&STARTS[3..4], false),
                _ => (&STARTS[..], true),
            };
            for args in starts {
                // The app gives no folder's name: it runs doze in it, where the old name is not known, and it is asked.
                let named = both.then(|| w.run(args));
                for ran in named.into_iter().chain([w.run_in_it(args)]) {
                    let said = format!("{}{}", ran.stdout, ran.stderr);
                    let case = format!("kept {kept}, {why:?}, {args:?}: {said}");
                    assert_ne!(ran.code, 0, "{case}");
                    assert!(said.contains(old), "{case}");
                    assert!(said.contains("nothing was started"), "{case}");
                    assert!(!w.serves(), "{case}");
                    assert!(!w.new.dir().join("clusters").exists(), "{case}");
                }
            }
        }
    }
}

/// The daemon by itself, with a `run/` that somebody made before it and without.
#[test]
fn a_daemon_does_not_start_beside_it_either() {
    if !setup::sockets() {
        return;
    }
    for run_first in [true, false] {
        for why in [
            None,
            Some(Stays::Locked),
            Some(Stays::Runs),
            Some(Stays::Unmovable),
        ] {
            // One that can be moved is not refused where the daemon moves it itself.
            if why.is_none() && !run_first {
                continue;
            }
            let mut w = world(false);
            if let Some(why) = why {
                w.stays(why);
            }
            if run_first && !w.new.dir().exists() {
                std::fs::create_dir_all(w.new.run_dir()).unwrap();
            }
            let said = w.daemon();
            let old = w.old.dir().file_name().unwrap().to_str().unwrap();
            assert!(said.contains(old), "{run_first}, {why:?}: {said}");
            assert!(said.contains("Nothing was started"), "{why:?}: {said}");
            assert!(!w.serves(), "{why:?}");
        }
        // The older doze's own still answers there.
        let w = world(false);
        let _answers = std::os::unix::net::UnixListener::bind(w.old.socket()).unwrap();
        let said = w.daemon();
        assert!(said.contains("runs from its old state folder"), "{said}");
        assert!(!w.new.dir().exists());
    }
}

/// The app looks who runs the stack: the command waits that moment out, and has the data.
#[test]
fn a_look_is_waited_for_and_every_start_moves_the_folder() {
    if !setup::sockets() {
        return;
    }
    for args in STARTS {
        let mut w = world(false);
        w.stays(Stays::Looked);
        let lock = w.lock.take().unwrap();
        let ends = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            lock.unlock().unwrap();
        });
        let ran = w.run(args);
        ends.join().unwrap();
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.stdout, ran.stderr);
        let note = "clusters/notes/last-container.json";
        assert!(w.new.dir().join(note).exists(), "{args:?}: {}", ran.stderr);
        assert!(!w.old.dir().exists(), "{args:?}");
        w.down();
    }
}

/// A person who says it has the last word, and what only stops or reads goes on.
#[test]
fn a_flag_answers_and_what_starts_nothing_goes_on() {
    if !setup::sockets() {
        return;
    }
    let mut w = world(true);
    w.stays(Stays::Runs);
    for args in [&["status"][..], &["down"], &["down", "--dry-run"]] {
        let ran = w.run(args);
        assert!(
            !ran.stderr.contains("nothing was started"),
            "{args:?}: {}",
            ran.stderr
        );
    }
    let empty = w.run(&["up", "--start-empty"]);
    assert_eq!(empty.code, 0, "{}", empty.stderr);
    assert!(w.serves() && w.old.dir().join("clusters/notes/mine").exists());
    w.down();
}

/// A number in an old record belongs to another process now: nothing is held up for that.
#[test]
fn a_number_that_another_process_has_now_holds_nothing_up() {
    if !setup::sockets() {
        return;
    }
    let me = std::process::id();
    let records = [
        // Another user's, by this doze and by an older one.
        "1\n1700000000\nterm 8000\nmark no-such-mark\n".to_owned(),
        "1\n1700000000\n".to_owned(),
        // This user's.
        format!("{me}\n1700000000\nterm 8000\nmark no-such-mark\n"),
    ];
    // By an older doze: a clock that stepped moves the start, so it may be the one.
    let maybe = format!("{me}\n1700000000\n");
    let w = world(true);
    std::fs::write(w.old.run_dir().join("backend-db.pid"), &maybe).unwrap();
    let refused = w.run(&["up"]);
    assert_ne!(refused.code, 0, "{}", refused.stderr);
    assert!(
        refused.stderr.contains("doze up --start-empty"),
        "{}",
        refused.stderr
    );
    let empty = w.run(&["up", "--start-empty"]);
    assert_eq!(empty.code, 0, "{}", empty.stderr);
    assert!(w.holds(&w.old, true));
    w.down();
    for record in records {
        let w = world(false);
        std::fs::write(w.old.run_dir().join("backend-db.pid"), &record).unwrap();
        let up = w.run(&["up"]);
        assert_eq!(up.code, 0, "{record}: {}", up.stderr);
        assert!(!w.old.dir().exists(), "{record}: {}", up.stderr);
        w.down();
    }
}

/// Every way out that a refusal names is one: with the reason gone, or by the flag with it there still.
#[test]
fn the_ways_out_of_a_refusal_work() {
    if !setup::sockets() {
        return;
    }
    // Each with what an app kept or with notes alone: every one waits for its locks.
    for (kept, why) in [true, false].into_iter().cycle().zip(ALL) {
        let mut w = world(kept);
        w.stays(why);
        let refused = w.run(&["up"]);
        assert_ne!(refused.code, 0, "{why:?}: {}", refused.stderr);
        assert!(
            refused.stderr.contains("doze up --start-empty"),
            "{}",
            refused.stderr
        );
        assert!(refused.stderr.contains("doze up"), "{}", refused.stderr);
        w.free();
        let up = w.run(&["up"]);
        assert_eq!(up.code, 0, "{why:?}: {}", up.stderr);
        assert!(!w.old.dir().exists() && w.holds(&w.new, kept), "{why:?}");
        w.down();

        let mut w = world(kept);
        w.stays(why);
        if why == Stays::Unmovable {
            // The record of the new one can be written: only the old one cannot go.
            w.writable(false);
        }
        for _ in 0..2 {
            let empty = w.run(&["up", "--start-empty"]);
            assert_eq!(empty.code, 0, "{why:?}: {}", empty.stderr);
            assert!(w.serves() && w.holds(&w.old, kept) && !w.holds(&w.new, kept));
            w.down();
        }
        // And it is not taken later either, when nothing holds it any more.
        w.free();
        for args in [&["up"][..], &["wake", "notes"], &["run", "--", "true"]] {
            let after = w.run(args);
            assert_eq!(after.code, 0, "{why:?}, {args:?}: {}", after.stderr);
            assert!(
                w.holds(&w.old, kept) && !w.holds(&w.new, kept),
                "{why:?}, {args:?}"
            );
            w.down();
        }
        let take = w.run(&["up", "--take-data"]);
        assert_eq!(take.code, 0, "{why:?}: {}", take.stderr);
        assert!(w.holds(&w.new, kept), "{why:?}: {}", take.stderr);
        w.down();
    }
}

/// Nothing can be written: then no flag helps, and none is named.
#[test]
fn a_home_that_cannot_be_written_is_said() {
    if !setup::sockets() {
        return;
    }
    let w = world(false);
    w.writable(false);
    let refused = w.run(&["up"]);
    w.writable(true);
    assert_ne!(refused.code, 0);
    let said = &refused.stderr;
    assert!(
        said.contains("is writable, then doze up") && !said.contains("--start-empty"),
        "{said}"
    );
    let up = w.run(&["up"]);
    assert_eq!(up.code, 0, "{}", up.stderr);
    assert!(w.holds(&w.new, false) && !w.old.dir().exists());
    w.down();
}

/// The question names both flags, in the app's way too, and each does what it says.
#[test]
fn asked_in_the_folder_both_answers_work() {
    if !setup::sockets() {
        return;
    }
    for kept in [true, false] {
        for (flag, takes) in [("--take-data", true), ("--start-empty", false)] {
            let w = world(kept);
            let asked = w.run_in_it(&["--json", "-y", "up", "--last"]);
            assert_eq!(asked.code, 9, "{}{}", asked.stdout, asked.stderr);
            let v: serde_json::Value = serde_json::from_str(&asked.stdout).unwrap();
            assert_eq!(
                v["error"]["old_folder"]["blocks"],
                serde_json::json!(["notes"])
            );
            assert!(asked.stdout.contains(flag), "{}", asked.stdout);
            let up = w.run_in_it(&["--json", "-y", "up", "--last", flag]);
            assert_eq!(up.code, 0, "{flag}: {}{}", up.stdout, up.stderr);
            assert_eq!(w.holds(&w.new, kept), takes, "{flag}");
            assert_eq!(w.holds(&w.old, kept), !takes, "{flag}");
            w.down();
        }
    }
}

/// The daemon by itself names `doze up`, and beside an older one that runs `doze down` first. So does doctor.
#[test]
fn the_ways_out_that_a_daemon_and_doctor_name_work() {
    if !setup::sockets() {
        return;
    }
    let w = world(false);
    std::fs::create_dir_all(w.new.run_dir()).unwrap();
    let said = w.daemon();
    assert!(said.contains("run doze up, which moves it"), "{said}");
    let doctor = w.run(&["doctor", "--look"]);
    assert!(
        doctor.stdout.contains("moves it or asks about it"),
        "{}",
        doctor.stdout
    );
    let up = w.run(&["up"]);
    assert_eq!(up.code, 0, "{}", up.stderr);
    assert!(w.holds(&w.new, false) && !w.old.dir().exists());
    w.down();

    let w = world(true);
    let hcl = std::fs::read_to_string(w.project.join("doze.hcl")).unwrap();
    let there = format!("data_dir = \"{}\"\n{hcl}", w.old.dir().display());
    std::fs::write(w.project.join("doze.hcl"), there).unwrap();
    let old = w.run(&["up"]);
    assert_eq!(old.code, 0, "{}", old.stderr);
    std::fs::write(w.project.join("doze.hcl"), hcl).unwrap();
    let said = w.daemon();
    assert!(said.contains("doze down"), "{said}");
    w.down();
    let up = w.run(&["up"]);
    assert_eq!(up.code, 0, "{}", up.stderr);
    assert!(
        w.holds(&w.new, true) && !w.old.dir().exists(),
        "{}",
        up.stderr
    );
    w.down();
}
