#![allow(clippy::unwrap_used)]

use super::*;
use std::cell::Cell;

/// A doze.hcl here is its line with the stack's name, or nothing.
const REAL: RealDisk = RealDisk(|file, wrote, line| {
    let text = match line {
        Line::In => wrote.name.as_str(),
        Line::Out => wrote.before.as_deref().unwrap_or_default(),
    };
    std::fs::write(file, text).map_err(|e| e.to_string())
});

/// What the disk does at one of the steps, the others counted from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    /// That step fails, and no other.
    Fails,
    /// It and all after it: the disk is full, or gone.
    FailsFromThen,
    /// It is done, and then doze is killed.
    KilledAfter,
}

struct Faulty {
    step: usize,
    at: At,
    n: Cell<usize>,
}

impl Faulty {
    fn next<E>(
        &self,
        does: impl FnOnce() -> Result<(), E>,
        failed: impl Fn(io::Error) -> E,
    ) -> Result<(), E> {
        let n = self.n.replace(self.n.get() + 1);
        let fails = match self.at {
            At::Fails => n == self.step,
            At::FailsFromThen => n >= self.step,
            At::KilledAfter => n > self.step,
        };
        match fails {
            true => Err(failed(io::Error::other("no space left"))),
            false => does(),
        }
    }
}

impl Disk for Faulty {
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.next(|| REAL.rename(from, to), |e| e)
    }
    fn write(&self, file: &Path, text: &[u8]) -> io::Result<()> {
        self.next(|| REAL.write(file, text), |e| e)
    }
    fn remove(&self, file: &Path) -> io::Result<()> {
        self.next(|| REAL.remove(file), |e| e)
    }
    fn record(&self, dir: &Path, change: &dyn Fn(&mut Project)) -> Result<(), crate::Error> {
        self.next(|| REAL.record(dir, change), crate::Error::Io)
    }
    fn line(&self, file: &Path, wrote: &Wrote, line: Line) -> Result<(), String> {
        self.next(|| REAL.line(file, wrote, line), |e| e.to_string())
    }
}

struct World {
    home: tempfile::TempDir,
    config: PathBuf,
    /// The stack's name goes with the data.
    writes: bool,
}

impl World {
    /// `own`: the project that starts has data itself.
    fn new(own: bool) -> World {
        // This file is two modules, one for each way.
        doze_os::fs::keep_to_windows(module_path!().ends_with("as_windows"));
        let home = tempfile::tempdir().unwrap();
        let config = home.path().join("new/doze.hcl");
        std::fs::create_dir_all(home.path().join("new")).unwrap();
        std::fs::write(&config, "").unwrap();
        let w = World {
            home,
            config,
            writes: false,
        };
        w.has("old-1", "theirs", "/gone/doze.hcl");
        if own {
            w.has("new-2", "ours", w.config.to_str().unwrap());
        }
        w
    }

    fn dir(&self, name: &str) -> PathBuf {
        self.home.path().join("projects").join(name)
    }

    fn has(&self, name: &str, what: &str, config: &str) {
        let block = self.dir(name).join("clusters/db");
        std::fs::create_dir_all(&block).unwrap();
        std::fs::write(block.join("what"), what).unwrap();
        crate::update(&self.dir(name), |p| {
            p.config = config.to_owned();
            p.name = "shop".into();
        })
        .unwrap();
    }

    fn line(&self) -> String {
        std::fs::read_to_string(&self.config).unwrap()
    }

    fn what(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir(name).join("clusters/db/what")).unwrap_or_default()
    }

    /// Every copy of a block's data under the home, and the folder it is in.
    fn all(&self) -> Vec<(String, String)> {
        let folders = std::fs::read_dir(self.home.path().join("projects")).unwrap();
        let names = folders.map(|e| e.unwrap().file_name().into_string().unwrap());
        let of = names.map(|n| (self.what(&n), n));
        let mut all: Vec<_> = of.filter(|(what, _)| !what.is_empty()).collect();
        all.sort();
        all
    }

    fn whats(&self) -> Vec<String> {
        self.all().into_iter().map(|(what, _)| what).collect()
    }

    /// What the command does: it goes on, or begins.
    fn run(&self, kind: Kind, disk: &dyn Disk) -> Result<(), Stopped> {
        let dir = self.dir("new-2");
        let here = Of {
            dir: &dir,
            config: &self.config,
            stack: "shop",
        };
        let plan = Plan::of(&dir).unwrap().unwrap_or_else(|| match kind {
            Kind::Take => {
                let old = crate::load(&self.dir("old-1")).unwrap().unwrap();
                let wrote = Wrote {
                    name: "visits".into(),
                    ..Wrote::default()
                };
                let line = self.writes.then(|| (self.config.clone(), wrote));
                Plan::take(&old, here).having(line)
            }
            Kind::GiveBack => {
                let taken = moved::taken(&dir).unwrap();
                let line = taken.wrote.clone().map(|w| (self.config.clone(), w));
                Plan::give_back(taken, here).having(line)
            }
        });
        plan.run(disk, &[], Held::default()).map(|_| ())
    }

    fn is_done(&self, kind: Kind, own: bool) {
        let ours = if own { "ours" } else { "" };
        match kind {
            Kind::Take => {
                assert_eq!(self.what("new-2"), "theirs");
                assert!(!self.dir("old-1").exists());
                let taken = moved::taken(&self.dir("new-2")).unwrap();
                assert_eq!(taken.state, self.dir("old-1"));
                assert_eq!(taken.aside.is_some(), own);
            }
            Kind::GiveBack => {
                assert_eq!(
                    (self.what("old-1").as_str(), self.what("new-2").as_str()),
                    ("theirs", ours)
                );
                let old = crate::load(&self.dir("old-1")).unwrap().unwrap();
                assert_eq!(old.config, "/gone/doze.hcl");
                assert!(moved::taken(&self.dir("old-1")).is_none());
                assert!(moved::left(&self.dir("new-2"), &self.dir("old-1")));
            }
        }
        let written = kind == Kind::Take && self.writes;
        assert_eq!(self.line(), if written { "visits" } else { "" });
        assert!(Plan::of(&self.dir("new-2")).unwrap().is_none());
    }
}

/// Each step in turn fails, or is the last. Nothing is lost, what is said is true, and the same command ends it.
#[test]
fn wherever_it_stops_the_same_command_ends_it() {
    for kind in [Kind::Take, Kind::GiveBack] {
        for (own, writes) in [(true, true), (true, false), (false, true), (false, false)] {
            for at in [At::Fails, At::FailsFromThen, At::KilledAfter] {
                let steps = (0..)
                    .take_while(|step| stopped_at(kind, (own, writes), at, *step))
                    .count();
                assert!(steps >= 4, "{kind:?} {own} {writes} {at:?}: {steps}");
            }
        }
    }
}

/// `false`: there is no such step.
fn stopped_at(kind: Kind, (own, writes): (bool, bool), at: At, step: usize) -> bool {
    let case = format!("{kind:?}, own {own}, writes {writes}, {at:?} {step}");
    let mut w = World::new(own);
    w.writes = writes;
    if kind == Kind::GiveBack {
        w.run(Kind::Take, &REAL).unwrap();
    }
    let (was, whats, line) = (w.all(), w.whats(), w.line());
    let disk = Faulty {
        step,
        at,
        n: Cell::new(0),
    };
    let ran = w.run(kind, &disk);
    assert_eq!(w.whats(), whats, "{case}: every copy is there once");
    let plan = Plan::of(&w.dir("new-2")).unwrap();
    if let Err(stopped) = &ran {
        assert_eq!(stopped.moved, w.all() != was, "{case}: {stopped:?}");
        assert!(!stopped.moved || plan.is_some(), "{case}: nothing says so");
        assert!(plan.is_some() || w.line() == line, "{case}: the line stays");
    }
    if let Some(plan) = plan.filter(Plan::has_moved) {
        for (_, name) in w.all() {
            let dir = doze_os::fs::shown(&w.dir(&name)).to_string();
            assert!(plan.places().contains(&dir), "{case}: {}", plan.places());
        }
        // Only what looked at it meanwhile.
        std::fs::create_dir_all(w.dir("new-2").join("run")).unwrap();
        for aside in legacy::set_aside(w.home.path()) {
            let wanted = legacy::wanted(w.home.path(), &aside.dir);
            assert!(matches!(wanted, Some(legacy::Wanted::HalfWay(_))), "{case}");
        }
    }
    if ran.is_err() {
        w.run(kind, &REAL)
            .unwrap_or_else(|e| panic!("{case}: {e:?}"));
    }
    w.is_done(kind, own);
    assert_eq!(w.whats(), whats, "{case}");
    disk.n.get() > step
}

/// Two commands go on with one plan: the one that comes second to its turn finds it done, and leaves everything as it is,
/// though its folders are there again, made by who looked at them.
#[test]
fn what_another_came_to_the_end_of_is_not_done_again() {
    for kind in [Kind::Take, Kind::GiveBack] {
        for own in [true, false] {
            let w = World::new(own);
            if kind == Kind::GiveBack {
                w.run(Kind::Take, &REAL).unwrap();
            }
            // Written down, and then killed.
            let disk = Faulty {
                step: 3,
                at: At::KilledAfter,
                n: Cell::new(0),
            };
            w.run(kind, &disk).unwrap_err();
            let second = Plan::of(&w.dir("new-2")).unwrap().unwrap();
            w.run(kind, &REAL).unwrap();
            let done = w.all();
            for dir in ["old-1", "new-2"] {
                std::fs::create_dir_all(w.dir(dir).join("run")).unwrap();
            }
            let stopped = second.run(&REAL, &[], Held::default()).unwrap_err();
            assert!(
                stopped.meanwhile && !stopped.moved,
                "{kind:?} {own}: {stopped:?}"
            );
            assert_eq!(w.all(), done, "{kind:?} {own}");
            assert!(Plan::of(&w.dir("new-2")).unwrap().is_none());
        }
    }
}

/// Another command wants the project's lock just before a folder is renamed to its place, and makes the folder for it. It did so
/// between the look at the place and the rename.
#[test]
fn a_folder_made_in_the_way_at_the_last_moment_stops_nothing() {
    /// How often it is made again, for each folder that comes there.
    struct Made(Cell<usize>, PathBuf);
    impl Disk for Made {
        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            if to == self.1 && self.0.get() > 0 {
                self.0.set(self.0.get() - 1);
                std::fs::create_dir_all(to.join("run")).unwrap();
                std::fs::write(to.join("run/doze.ctl.lock"), "").unwrap();
            }
            REAL.rename(from, to)
        }
        fn write(&self, file: &Path, text: &[u8]) -> io::Result<()> {
            REAL.write(file, text)
        }
        fn remove(&self, file: &Path) -> io::Result<()> {
            REAL.remove(file)
        }
        fn record(&self, dir: &Path, change: &dyn Fn(&mut Project)) -> Result<(), crate::Error> {
            REAL.record(dir, change)
        }
        fn line(&self, file: &Path, wrote: &Wrote, line: Line) -> Result<(), String> {
            REAL.line(file, wrote, line)
        }
    }
    for kind in [Kind::Take, Kind::GiveBack] {
        let w = World::new(true);
        if kind == Kind::GiveBack {
            w.run(Kind::Take, &REAL).unwrap();
        }
        let whats = w.whats();
        let disk = Made(Cell::new(3), w.dir("new-2"));
        w.run(kind, &disk).unwrap();
        assert_eq!(disk.0.get(), 0, "{kind:?}: it was in the way");
        w.is_done(kind, true);
        assert_eq!(w.whats(), whats, "{kind:?}");
    }
}

/// The first step that cannot be undone is not begun beside something that runs.
#[test]
fn nothing_moves_while_a_folder_is_in_use() {
    for busy in ["old-1", "new-2"] {
        let w = World::new(true);
        let lock = w.dir(busy).join("run/doze.daemon.lock");
        std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
        let held = std::fs::File::create(&lock).unwrap();
        held.lock().unwrap();
        let was = w.all();
        let stopped = w.run(Kind::Take, &REAL).unwrap_err();
        assert!(!stopped.moved, "{stopped:?}");
        assert_eq!(w.all(), was);
        assert!(Plan::of(&w.dir("new-2")).unwrap().is_none());
    }
}

/// Another command waits for the lock, and makes the folder anew each time that it is gone: before the data gets there.
struct Beside {
    times: Cell<usize>,
    here: PathBuf,
}

impl Disk for Beside {
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if to == self.here && self.times.get() > 0 {
            self.times.set(self.times.get() - 1);
            std::fs::create_dir_all(to.join("run")).unwrap();
            std::fs::write(to.join("run/doze.ctl.lock"), "").unwrap();
        }
        REAL.rename(from, to)
    }
    fn write(&self, file: &Path, text: &[u8]) -> io::Result<()> {
        REAL.write(file, text)
    }
    fn remove(&self, file: &Path) -> io::Result<()> {
        REAL.remove(file)
    }
    fn record(&self, dir: &Path, change: &dyn Fn(&mut Project)) -> Result<(), crate::Error> {
        REAL.record(dir, change)
    }
    fn line(&self, file: &Path, wrote: &Wrote, line: Line) -> Result<(), String> {
        REAL.line(file, wrote, line)
    }
}

#[test]
fn a_folder_that_a_waiting_command_makes_meanwhile_makes_room() {
    for own in [false, true] {
        let w = World::new(own);
        let beside = Beside {
            times: Cell::new(2),
            here: w.dir("new-2"),
        };
        w.run(Kind::Take, &beside).unwrap();
        assert_eq!(beside.times.get(), 0);
        w.is_done(Kind::Take, own);
    }
}

/// The app looks who runs a stack: for that instant it has the lock too, and is not taken for a daemon.
#[test]
fn a_look_at_the_lock_is_waited_for() {
    let w = World::new(true);
    let lock = w.dir("old-1").join("run/doze.daemon.lock");
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let looks = std::fs::File::create(&lock).unwrap();
    looks.lock_shared().unwrap();
    let ends = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        looks.unlock().unwrap();
    });
    w.run(Kind::Take, &REAL).unwrap();
    ends.join().unwrap();
    w.is_done(Kind::Take, true);
}

/// Another project came to be where the data goes back to.
#[test]
fn what_is_in_the_way_is_left_alone() {
    let w = World::new(true);
    w.run(Kind::Take, &REAL).unwrap();
    w.has("old-1", "another's", "/gone/doze.hcl");
    let was = w.all();
    let stopped = w.run(Kind::GiveBack, &REAL).unwrap_err();
    assert!(
        !stopped.moved && stopped.why.contains("move that away first"),
        "{stopped:?}"
    );
    assert_eq!(w.all(), was);
}

#[test]
fn a_folder_set_aside_with_data_is_never_said_to_be_nobodys() {
    let w = World::new(true);
    w.run(Kind::Take, &REAL).unwrap();
    let aside = legacy::set_aside(w.home.path()).remove(0).dir;
    let wanted = || legacy::wanted(w.home.path(), &aside);
    assert!(matches!(wanted(), Some(legacy::Wanted::ToGiveBack(p)) if p.ends_with("new")));
    crate::update(&w.dir("new-2"), |p| p.extra.clear()).unwrap();
    assert_eq!(wanted(), Some(legacy::Wanted::Holds(vec!["db".into()])));
    std::fs::remove_dir_all(aside.join("clusters")).unwrap();
    assert_eq!(wanted(), None);
}

/// Written down, and then what was to move went away: no command ends it, and none of what is said is untrue.
#[test]
fn a_plan_whose_folder_is_gone_says_what_to_delete() {
    for own in [true, false] {
        let w = World::new(own);
        // The plan, and a note in each folder.
        let step = if own { 2 } else { 1 };
        let killed = Faulty {
            step,
            at: At::KilledAfter,
            n: Cell::new(0),
        };
        w.run(Kind::Take, &killed).unwrap_err();
        let plan = || Plan::of(&w.dir("new-2")).unwrap().unwrap();
        assert_eq!(plan().hopeless(), None, "it is all there");
        std::fs::remove_dir_all(w.dir("old-1")).unwrap();
        let file = w.dir("new-2.moving");
        assert_eq!(plan().hopeless(), Some((w.dir("old-1"), file.clone())));
        let stopped = w.run(Kind::Take, &REAL).unwrap_err();
        assert!(!stopped.moved && file.exists(), "{stopped:?}");
        assert_eq!(w.what("new-2"), if own { "ours" } else { "" });
    }
}

/// Its first folder moved: it is not said that nothing did.
#[test]
fn a_plan_that_moved_something_is_not_hopeless() {
    let w = World::new(true);
    let killed = Faulty {
        step: 3,
        at: At::KilledAfter,
        n: Cell::new(0),
    };
    w.run(Kind::Take, &killed).unwrap_err();
    let plan = Plan::of(&w.dir("new-2")).unwrap().unwrap();
    assert!(plan.has_moved());
    std::fs::remove_dir_all(w.dir("old-1")).unwrap();
    assert_eq!(plan.hopeless(), None);
}

/// The second folder does not go: the first one is back, and nothing says that anything is half way.
#[test]
fn one_move_that_fails_takes_the_one_before_it_back() {
    /// It counts renames only.
    struct SecondFails(Cell<usize>);
    impl Disk for SecondFails {
        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            match self.0.replace(self.0.get() + 1) {
                1 => Err(io::Error::other("no")),
                _ => REAL.rename(from, to),
            }
        }
        fn write(&self, file: &Path, text: &[u8]) -> io::Result<()> {
            REAL.write(file, text)
        }
        fn remove(&self, file: &Path) -> io::Result<()> {
            REAL.remove(file)
        }
        fn record(&self, dir: &Path, change: &dyn Fn(&mut Project)) -> Result<(), crate::Error> {
            REAL.record(dir, change)
        }
        fn line(&self, file: &Path, wrote: &Wrote, line: Line) -> Result<(), String> {
            REAL.line(file, wrote, line)
        }
    }
    for kind in [Kind::Take, Kind::GiveBack] {
        let w = World::new(true);
        if kind == Kind::GiveBack {
            w.run(Kind::Take, &REAL).unwrap();
        }
        let was = w.all();
        let disk = SecondFails(Cell::new(0));
        let stopped = w.run(kind, &disk).unwrap_err();
        assert_eq!(disk.0.get(), 3, "{kind:?}: there, not there, and back");
        assert!(!stopped.moved, "{kind:?}: {stopped:?}");
        assert_eq!(w.all(), was, "{kind:?}");
        assert_eq!(Plan::of(&w.dir("new-2")).unwrap(), None, "{kind:?}");
    }
}
