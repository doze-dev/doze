//! What runs in a state folder is what its daemon's lock proves; a daemon is asked to stop and never killed; a folder is
//! deleted only when nobody has it, looked at once more under the lock. Every process here is one the test started.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use doze_daemon::ctl::{RunDir, StackLock};
use doze_daemon::state_folder::{Runs, STOP_WAIT, delete, forget, runs, serves, stop};
use doze_projects::{StackKey, deleted};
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

    /// The one that doze gives the project in `project`.
    fn folder_of(&self, project: &Path) -> PathBuf {
        let key = StackKey::for_config(&self.home(), &project.join("doze.hcl"));
        self.folder(&key.slug())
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
    let dir = w.folder_of(Path::new("/wörk/my shop"));
    assert_eq!(serves(&dir), None);
    drop(held(&dir, "12 1.0\nserves /wörk/my shop\n"));
    assert_eq!(serves(&dir), Some("/wörk/my shop".into()));
    doze_daemon::stop_leftovers(&dir, &mut |_| {}).unwrap();
    assert_eq!(serves(&dir), Some("/wörk/my shop".into()));
    // Cut short while it was written, or another project's: neither says whose the folder is.
    for said in ["12 1.0\nserves /wörk/my shop", "12 1.0\nserves /wörk/my\n"] {
        drop(held(&dir, said));
        assert_eq!(serves(&dir), None, "{said:?}");
    }
}

/// A doze from before the lock said it ran the stack: its record is all that knows the project, and Remove deletes that.
#[test]
fn a_stack_taken_off_the_list_leaves_word_of_its_project() {
    let w = World::new();
    let project = w.tmp.path().join("work/shop");
    std::fs::create_dir_all(&project).unwrap();
    let project = std::fs::canonicalize(project).unwrap();
    let config = project.join("doze.hcl");
    for (config, want) in [
        (config.as_path(), Some(&project)),
        (Path::new("/other/doze.hcl"), None),
    ] {
        let dir = w.folder_of(&project);
        drop(held(&dir, "down\n"));
        let record = format!("{{\"schema\": 1, \"config\": {config:?}}}");
        std::fs::write(dir.join("project.json"), record).unwrap();
        let taken = StackLock::take(&RunDir::of(&dir)).unwrap();
        assert!(forget(&dir).unwrap_err().contains("is in use"));
        assert!(dir.join("project.json").exists());
        drop(taken);
        assert_eq!(forget(&dir), Ok(()));
        assert!(!dir.join("project.json").exists() && dir.join("data").exists());
        assert_eq!(serves(&dir).as_ref(), want);
    }
    // One whose folder is gone altogether is off the list, and gets no new folder.
    let none = w.home().join("projects/none-1");
    assert_eq!(forget(&none), Ok(()));
    assert!(!none.exists());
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
    // The order's deadline, the longest a block may take after it, and a reset that has to end first.
    assert!(STOP_WAIT > Duration::from_secs(120 + 120 + 20));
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
    // Proven, and doze's own for the containers that projects share.
    let shares = w.folder("odd-1");
    std::fs::write(shares.join("shares.json"), "{}").unwrap();
    let _lock = held(&shares, &format!("{pid} {its}\n"));
    let said = stop(&shares, (pid, &its), &mut |_| {}).unwrap_err();
    assert!(said.contains("projects share"), "{said}");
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

/// A `doze up` while the files go: the folder has its name no more, so the stack gets a new one, and loses nothing.
#[test]
fn a_stack_that_starts_during_a_deletion_has_a_folder_of_its_own() {
    let w = World::new();
    let (home, dir) = (w.home(), w.folder("old-1"));
    for n in 0..4000 {
        std::fs::write(dir.join(format!("run/{n}")), "x").unwrap();
    }
    let ends = {
        let dir = dir.clone();
        std::thread::spawn(move || delete(&home, &dir))
    };
    while dir.join("data").exists() {
        std::thread::yield_now();
    }
    let lock = StackLock::take(&RunDir::of(&dir)).unwrap();
    std::fs::write(dir.join("new"), "x").unwrap();
    assert_eq!(ends.join().unwrap(), Ok(()));
    assert!(dir.join("new").exists() && !dir.join("data").exists());
    let none = StackLock::try_take(&RunDir::of(&dir)).unwrap();
    assert!(none.is_none(), "the lock is not that of the folder");
    drop(lock);
    let names: Vec<_> = std::fs::read_dir(w.home().join("projects"))
        .unwrap()
        .collect();
    assert_eq!(names.len(), 1, "{names:?}");
}

/// One that waited for the lock of a folder that got another name meanwhile: the lock it gets keeps nobody out.
#[test]
fn who_waited_for_the_lock_of_a_deleted_folder_takes_the_new_ones() {
    let w = World::new();
    let dir = w.folder("old-1");
    let first = StackLock::take(&RunDir::of(&dir)).unwrap();
    let waits = {
        let dir = dir.clone();
        std::thread::spawn(move || StackLock::take(&RunDir::of(&dir)).unwrap())
    };
    std::thread::sleep(Duration::from_millis(300));
    std::fs::rename(&dir, deleted::name_for(&dir).unwrap()).unwrap();
    drop(first);
    let _second = waits.join().unwrap();
    let run = RunDir::of(&dir);
    assert!(run.path().exists(), "it has the old folder's lock");
    assert!(StackLock::try_take(&run).unwrap().is_none());
}

/// doze was killed after it gave the folder its other name.
#[test]
fn what_a_deletion_cut_short_left_is_no_stack_and_can_be_deleted() {
    let w = World::new();
    let dir = w.folder("old-1");
    std::fs::write(
        dir.join("run/doze.pid"),
        format!("{}\n", std::process::id()),
    )
    .unwrap();
    let left = deleted::name_for(&dir).unwrap();
    assert!(deleted::is_remnant(&left) && !deleted::is_remnant(&dir));
    std::fs::rename(&dir, &left).unwrap();
    assert!(doze_projects::running(&w.home()).is_empty());
    // The same stack again, deleted again: neither is in the way of the other.
    let again = w.folder("old-1");
    assert_eq!(delete(&w.home(), &again), Ok(()));
    assert!(!again.exists() && left.exists());
    std::fs::remove_file(left.join("run/doze.pid")).unwrap();
    assert_eq!(delete(&w.home(), &left), Ok(()));
    assert_eq!(
        std::fs::read_dir(w.home().join("projects"))
            .unwrap()
            .count(),
        0
    );
}

/// Each takes the lock for moving folders first, and those in the folder after it: neither finds the other's, and is refused.
#[test]
fn a_folder_is_deleted_while_a_project_moves_there() {
    let w = World::new();
    let base = w.tmp.path().canonicalize().unwrap();
    let (home, project) = (base.join("josé/.doze"), base.join("code/shop"));
    std::fs::create_dir_all(&project).unwrap();
    let config = project.join("doze.hcl");
    std::fs::write(&config, "").unwrap();
    let new = StackKey::for_config(&home, &project);
    let slug = doze_projects::legacy::legacy_slugs(&project).pop().unwrap();
    let old = StackKey::new(home.join("projects").join(slug));
    for round in 0..150 {
        doze_projects::update(old.dir(), |p| p.config = config.display().to_string()).unwrap();
        std::fs::write(old.dir().join("data"), "kept").unwrap();
        std::fs::create_dir_all(new.run_dir()).unwrap();
        let windows = round % 2 == 1;
        let (deleted, adopted) = std::thread::scope(|s| {
            let deletes = s.spawn(|| {
                doze_os::fs::keep_to_windows(windows);
                delete(&home, new.dir())
            });
            let adopts = s.spawn(|| {
                doze_os::fs::keep_to_windows(windows);
                doze_projects::legacy::adopt(&home, &project)
            });
            (deletes.join().unwrap(), adopts.join().unwrap())
        });
        let moved = matches!(adopted, Some(doze_projects::legacy::Legacy::Adopted { .. }));
        assert!(
            moved && new.dir().join("data").exists(),
            "{round}: {adopted:?}"
        );
        // The folder is the project's by then, or was away for the moment of the move.
        let said = deleted.err().unwrap_or_default();
        assert!(
            !said.contains("in use") && !said.contains("locked"),
            "{round}: {said}"
        );
        std::fs::remove_dir_all(home.join("projects")).unwrap();
    }
}

/// Who has the lock may set the folder aside to move another into its place: a folder that the one who waits made anew
/// would be in the way of that ("Directory not empty").
#[test]
fn who_waits_for_the_lock_makes_no_folder_in_place_of_one_that_is_moved() {
    let w = World::new();
    let (dir, aside) = (w.folder("shop-1"), w.home().join("projects/aside-1"));
    let run = RunDir::of(&dir);
    let has = StackLock::take(&run).unwrap();
    let (said, first) = std::sync::mpsc::channel();
    let waits = std::thread::spawn(move || {
        let mut say = |w: &doze_daemon::ctl::Waited| drop(said.send(w.to_string()));
        StackLock::take_saying(&run, Some(Duration::from_secs(20)), &mut say)
    });
    first.recv_timeout(Duration::from_secs(10)).unwrap();
    std::fs::rename(&dir, &aside).unwrap();
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(20));
        assert!(!dir.exists(), "it was made anew");
    }
    drop(has);
    // The lock it waited for is that of the folder with the other name.
    assert!(waits.join().unwrap().unwrap().is_some());
    assert!(dir.join("run").exists());
}

/// The words of another project's lock in this one's file do not get that project's daemon killed; its own do, wherever the
/// data folder is.
#[test]
fn only_the_daemon_of_this_project_is_killed() {
    let mut w = World::new();
    let project = |w: &World, name: &str| {
        let at = w.tmp.path().join(name);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::canonicalize(at).unwrap()
    };
    let (ours, other) = (project(&w, "ours"), project(&w, "other"));
    let (dir, own_place) = (w.folder_of(&ours), w.folder("elsewhere"));
    for (dir, serves, dies) in [
        (&dir, &other, false),
        (&dir, &ours, true),
        (&own_place, &ours, true),
    ] {
        let pid = w.leader();
        let words = format!("{pid} {}\nserves {}\n", mark(pid), serves.display());
        let lock = held(dir, &words);
        let killed = doze_daemon::state_folder::kill(dir, pid);
        let mut child = w.children.pop().unwrap();
        if dies {
            assert_eq!(killed, Ok(()));
            assert!(!child.wait().unwrap().success());
        } else {
            let why = killed.unwrap_err();
            assert!(why.contains("another project"), "{why}");
            assert!(child.try_wait().unwrap().is_none(), "it was killed");
            child.kill().unwrap();
            child.wait().unwrap();
        }
        drop(lock);
    }
}
