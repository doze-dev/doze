//! doze's own daemon for the containers that projects share, in every state it can be in: neither it nor its folder is ever
//! left behind, by no spelling of the home, and no clear touches them, with an id from an older list neither. No stack lists
//! it, so it once was: "a stack's daemon, for a doze.hcl that is gone" with a Stop, then its folder with a Delete.

use std::path::{Path, PathBuf};

use doze_projects::shared;

use super::tests::{Says, id_of, routes_of};
use super::{Machine, chosen, clear, clear_these, find, gather_with, plan_clear};
use crate::settings::record::Record;

/// What the daemon left on the disk, and whether `ps` lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Its {
    /// `ps` lists it, and its folder is not made yet.
    Starting,
    Runs,
    /// Stopped in an orderly way: no pid file.
    Stopped,
    /// Its pid file names a process that is gone.
    Crashed,
    /// Somebody deleted the record in the folder.
    RecordGone,
}

const ALL: [Its; 5] = [
    Its::Starting,
    Its::Runs,
    Its::Stopped,
    Its::Crashed,
    Its::RecordGone,
];

/// How the app has the home, and how the daemon was started with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spelled {
    Real,
    #[cfg(unix)]
    Link,
    Slash,
}

const SPELLED: &[Spelled] = &[
    Spelled::Real,
    #[cfg(unix)]
    Spelled::Link,
    Spelled::Slash,
];

struct World {
    tmp: tempfile::TempDir,
}

impl World {
    /// With a space in the path, as a person's folder may have.
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("my home");
        std::fs::create_dir_all(real.join("projects")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, tmp.path().join("link")).unwrap();
        World { tmp }
    }

    fn home(&self, how: Spelled) -> PathBuf {
        let at = |name: &str| self.tmp.path().join(name);
        match how {
            Spelled::Real => at("my home"),
            #[cfg(unix)]
            Spelled::Link => at("link"),
            Spelled::Slash => PathBuf::from(format!("{}/", at("my home").display())),
        }
    }

    fn look(&self, home: &Path, ps: &str) -> Machine {
        let resolver = self.tmp.path().join("resolver");
        std::fs::create_dir_all(&resolver).unwrap();
        let mut m = gather_with(&[], (ps, &Says::of(home)), &routes_of(home, &resolver));
        m.admin = true;
        m
    }
}

/// The daemon of `home`, as `ps` lists it.
fn listed(pid: u32, home: &Path) -> String {
    format!(
        "{pid} 1 Fri Nov  6 20:00:00 2026 /Applications/Doze.app/Contents/MacOS/doze __daemon --config {}\n",
        shared::config(home).display()
    )
}

/// Its folder under `home` as `its` leaves it.
fn folder(home: &Path, its: Its) -> PathBuf {
    let key = shared::key(home);
    if its != Its::Starting {
        std::fs::create_dir_all(key.run_dir()).unwrap();
        std::fs::write(key.journal(), "").unwrap();
    }
    if !matches!(its, Its::Starting | Its::RecordGone) {
        std::fs::write(key.dir().join(shared::RECORD), "{}").unwrap();
    }
    if its == Its::Crashed {
        std::fs::write(key.pid_file(), "999999999\n").unwrap();
    }
    key.dir().to_path_buf()
}

/// Nothing is offered, and nothing of `ids`, which an older list may have had, is done.
fn left_alone(m: &Machine, ids: &[String], case: &str) {
    assert_eq!(find(m), [], "{case}");
    assert!(chosen(ids, m).is_empty(), "{case}");
    assert!(plan_clear(ids, m).is_empty(), "{case}");
    let mut hands = Record::default();
    clear_these(ids, m, &mut hands);
    for id in ids {
        let done = clear(id, m, &mut hands);
        assert!(done.bad, "{case}: {done:?}");
        clear_these(std::slice::from_ref(id), m, &mut hands);
    }
    assert!(hands.asked.is_empty(), "{case}: {:?}", hands.asked);
}

#[test]
fn neither_the_daemon_nor_its_folder_is_ever_left_behind() {
    for its in ALL {
        for &app in SPELLED {
            for &daemon in SPELLED {
                let w = World::new();
                let started = w.home(daemon);
                // With no record in it, only the name of the folder says whose it is.
                if its == Its::RecordGone && shared::key(&started) != shared::key(&w.home(app)) {
                    continue;
                }
                let dir = folder(&started, its);
                let ps = match its {
                    Its::Starting | Its::Runs => listed(101, &started),
                    _ => String::new(),
                };
                let m = w.look(&w.home(app), &ps);
                let ids = [id_of(101), format!("dir:{}", dir.display())];
                left_alone(&m, &ids, &format!("{its:?}, {app:?}, {daemon:?}"));
            }
        }
    }
}

/// The folder has the only record of what projects share: with it in there, no name of a folder makes it nobody's.
#[test]
fn a_folder_with_the_record_in_it_stays_whatever_its_name() {
    let w = World::new();
    let home = w.home(Spelled::Real);
    let dir = home.join("projects/old-1a2b3c4d");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(shared::RECORD), "{}").unwrap();
    let id = format!("dir:{}", dir.display());
    let mut m = w.look(&home, "");
    left_alone(&m, std::slice::from_ref(&id), "under another name");
    // With a look at the machine that has not seen it, the deletion looks for itself.
    for d in &mut m.dirs {
        d.shares = false;
        d.size = "2 B".into();
    }
    let mut hands = Record::default();
    let done = clear(&id, &m, &mut hands);
    assert!(done.bad && done.said.contains("projects share"), "{done:?}");
    assert!(hands.asked.is_empty(), "{:?}", hands.asked);
}
