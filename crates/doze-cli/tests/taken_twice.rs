//! Two commands that both decided to take over, or to give back, the same data: one does it, the other changes nothing.
//! And what is said of data that is not there any more.
#![cfg(unix)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "support/fixture.rs"]
mod fixture;
// The daemon is a real one, so what asks for a scripted one's socket is not used.
#[allow(dead_code)]
#[path = "support/setup.rs"]
mod setup;

use doze_cli::Terminals;
use doze_projects::half_way::{Disk, Line, Of, Plan, RealDisk};
use doze_projects::moved::Wrote;
use doze_projects::moves::Held;
use doze_projects::{Project, StackKey, legacy, moved};
use std::cell::{Cell, RefCell};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

const PERSON: Terminals = Terminals {
    stdin: true,
    stdout: true,
    stderr: true,
};

/// A project whose folder was renamed, with data under its old name.
struct World {
    sb: fixture::Sandbox,
    host: fixture::FakeHost,
    old: StackKey,
    new: StackKey,
    here: PathBuf,
}

fn world() -> World {
    let (sb, mut host, _) = setup::prepare(&["project bare".to_owned()]);
    host.daemon_exe = Some(sb.program());
    let hcl = format!(
        "stack = \"shop\"\nhome = \"{}\"\n\napp \"notes\" {{\n  run = \"sleep 600\"\n}}\n",
        sb.home().display()
    );
    let config = sb.project().join("doze.hcl");
    std::fs::write(&config, hcl).unwrap();
    let old = StackKey::for_config(&sb.home(), &config);
    has(&old, "mine");
    doze_projects::update(old.dir(), |p| {
        p.config = config.to_string_lossy().into_owned();
        p.name = "shop".into();
        moved::note_folder(p, &config);
    })
    .unwrap();
    let here = sb.root.join("renamed");
    std::fs::rename(sb.project(), &here).unwrap();
    let new = StackKey::for_config(&sb.home(), &here.join("doze.hcl"));
    World {
        sb,
        host,
        old,
        new,
        here,
    }
}

fn has(key: &StackKey, file: &str) {
    let data = key.dir().join("clusters/notes");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join(file), "kept").unwrap();
}

fn holds(key: &StackKey, file: &str) -> bool {
    key.dir().join("clusters/notes").join(file).exists()
}

fn doze(program: &Path, here: &Path, args: &[&str]) -> Command {
    let mut doze = Command::new(program);
    doze.args(args)
        .current_dir(here)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    doze
}

fn said(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

impl World {
    fn run(&self, term: Terminals, args: &[&str]) -> fixture::Ran {
        fixture::run_in(&self.sb, &self.host, term, false, &self.here, args)
    }

    /// The data is the project's now, once, and nothing was made in the place it was in.
    fn is_taken(&self, case: &str) {
        assert!(holds(&self.new, "mine"), "{case}: it starts empty");
        assert!(!self.old.dir().exists(), "{case}: a lock made it anew");
        let aside = legacy::set_aside(&self.sb.home());
        let lost = aside.iter().any(|a| a.dir.join("clusters").exists());
        assert!(!lost, "{case}: {aside:?}");
    }
}

impl Drop for World {
    fn drop(&mut self) {
        for key in [&self.old, &self.new] {
            if let Some(p) = doze_projects::daemon_pid(key).filter(|p| p.alive) {
                let _ = doze_os::process::terminate(p.pid);
            }
        }
    }
}

/// It is asked in one window, and done in another before the answer comes. Whether that one's stack still runs or not.
#[test]
fn an_answer_that_comes_after_another_took_the_data_changes_nothing() {
    if !setup::sockets() {
        return;
    }
    for stops in [false, true] {
        let mut w = world();
        let (program, here) = (w.sb.program(), w.here.clone());
        w.host.answers.borrow_mut().push_back("1".into());
        w.host.at_question = Some(Box::new(move || {
            let took = doze(&program, &here, &["up", "--take-data"])
                .output()
                .unwrap();
            assert!(took.status.success(), "{}", said(&took));
            if stops {
                let down = doze(&program, &here, &["down"]).output().unwrap();
                assert!(down.status.success(), "{}", said(&down));
            }
        }));
        let late = w.run(PERSON, &["up"]);
        w.is_taken(&late.stderr);
        assert_ne!(late.code, 0, "{}", late.stderr);
        assert!(!late.stderr.contains("took over what"), "{}", late.stderr);
        assert!(late.stderr.contains("nothing was moved"), "{}", late.stderr);
        // What it names as the way out is one.
        let again = w.run(Terminals::default(), &["up"]);
        assert_eq!(again.code, 0, "{}", again.stderr);
        assert!(moved::taken(w.new.dir()).is_some());
    }
}

#[test]
fn of_two_at_once_one_takes_the_data() {
    if !setup::sockets() {
        return;
    }
    for _ in 0..5 {
        let w = world();
        // It has something itself, which is set aside once.
        has(&w.new, "own");
        let go = || {
            doze(&w.sb.program(), &w.here, &["up", "--take-data"])
                .spawn()
                .unwrap()
        };
        let both = [go(), go()].map(|c| c.wait_with_output().unwrap());
        let words = both.each_ref().map(said);
        assert!(holds(&w.new, "mine"), "it starts empty: {words:?}");
        assert!(!w.old.dir().exists(), "{words:?}");
        let took = words.iter().filter(|s| s.contains("took over what"));
        assert_eq!(took.count(), 1, "{words:?}");
        let kept = legacy::set_aside(&w.sb.home());
        let kept = kept.iter().map(|a| StackKey::new(&a.dir));
        let kept = kept.filter(|k| k.dir().join("clusters").exists());
        let kept: Vec<_> = kept.collect();
        assert!(kept.len() == 1 && kept.iter().all(|k| holds(k, "own")));
    }
}

#[test]
fn of_two_at_once_one_gives_the_data_back() {
    if !setup::sockets() {
        return;
    }
    for _ in 0..5 {
        let w = world();
        has(&w.new, "own");
        let take = w.run(Terminals::default(), &["up", "--take-data"]);
        assert_eq!(take.code, 0, "{}", take.stderr);
        assert_eq!(w.run(Terminals::default(), &["down"]).code, 0);
        let go = || {
            doze(&w.sb.program(), &w.here, &["up", "--give-data-back"])
                .spawn()
                .unwrap()
        };
        let both = [go(), go()].map(|c| c.wait_with_output().unwrap());
        let words = both.each_ref().map(said);
        assert!(holds(&w.old, "mine") && holds(&w.new, "own"), "{words:?}");
        let gave = words.iter().filter(|s| s.contains("put the data back"));
        assert_eq!(gave.count(), 1, "{words:?}");
    }
}

const REAL: RealDisk = RealDisk(|_, _, _| Ok(()));

/// Before its step `at`, does `then`: goes on (true), or is killed.
struct Before<'a> {
    at: usize,
    n: Cell<usize>,
    then: RefCell<Box<dyn FnMut() -> bool + 'a>>,
    dead: Cell<bool>,
}

impl<'a> Before<'a> {
    fn step(at: usize, then: impl FnMut() -> bool + 'a) -> Before<'a> {
        Before {
            at,
            n: Cell::new(0),
            then: RefCell::new(Box::new(then)),
            dead: Cell::new(false),
        }
    }

    fn next<E>(
        &self,
        does: impl FnOnce() -> Result<(), E>,
        failed: impl Fn(io::Error) -> E,
    ) -> Result<(), E> {
        if self.n.replace(self.n.get() + 1) == self.at {
            self.dead.set(!(self.then.borrow_mut())());
        }
        match self.dead.get() {
            true => Err(failed(io::Error::other("killed"))),
            false => does(),
        }
    }
}

impl Disk for Before<'_> {
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.next(|| REAL.rename(from, to), |e| e)
    }
    fn write(&self, file: &Path, text: &[u8]) -> io::Result<()> {
        self.next(|| REAL.write(file, text), |e| e)
    }
    fn remove(&self, file: &Path) -> io::Result<()> {
        self.next(|| REAL.remove(file), |e| e)
    }
    fn record(
        &self,
        dir: &Path,
        change: &dyn Fn(&mut Project),
    ) -> Result<(), doze_projects::Error> {
        self.next(|| REAL.record(dir, change), doze_projects::Error::Io)
    }
    fn line(&self, file: &Path, wrote: &Wrote, line: Line) -> Result<(), String> {
        REAL.line(file, wrote, line)
    }
}

const TAKE: &[&str] = &["up", "--take-data"];
const BACK: &[&str] = &["up", "--give-data-back"];

impl World {
    /// With data of its own; for the way back, with the other's taken over.
    fn about_to(args: &[&str]) -> World {
        let w = world();
        has(&w.new, "own");
        if args == BACK {
            w.ok(TAKE);
            w.ok(&["down"]);
        }
        w
    }

    fn ok(&self, args: &[&str]) {
        let ran = self.run(Terminals::default(), args);
        assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.stdout, ran.stderr);
    }

    /// What `doze up` does with the folders, with its lock, on `disk`.
    fn moves(&self, args: &[&str], disk: &dyn Disk) -> bool {
        let config = self.here.join("doze.hcl");
        let here = Of {
            dir: self.new.dir(),
            config: &config,
            stack: "shop",
        };
        let run = doze_daemon::ctl::RunDir::of(self.new.dir());
        let lock = doze_daemon::ctl::StackLock::take(&run).unwrap();
        let plan = match args == TAKE {
            true => Plan::take(&doze_projects::load(self.old.dir()).unwrap().unwrap(), here),
            false => Plan::give_back(moved::taken(self.new.dir()).unwrap(), here),
        };
        plan.run(disk, &[self.new.dir()], Held::given(lock)).is_ok()
    }

    /// Both data are there once, each where it belongs once `args` is done.
    fn is_done(&self, args: &[&str], case: &str) {
        let taken = args == TAKE;
        let (at, not) = match taken {
            true => (&self.new, &self.old),
            false => (&self.old, &self.new),
        };
        assert!(holds(at, "mine") && !holds(not, "mine"), "{case}");
        let aside = legacy::set_aside(&self.sb.home());
        let aside = aside.iter().map(|a| StackKey::new(&a.dir));
        let own: Vec<_> = aside.filter(|k| holds(k, "own")).collect();
        assert_eq!(own.len(), usize::from(taken), "{case}");
        assert_eq!(holds(&self.new, "own"), !taken, "{case}");
        assert_eq!(moved::taken(self.new.dir()).is_some(), taken, "{case}");
    }
}

/// Until `doze` waits for the other one, which it says, or ended.
fn waits(doze: &mut Child, said: &mut String) {
    let mut one = [0];
    while !said.contains("waiting for another")
        && doze.stderr.as_mut().unwrap().read(&mut one).unwrap() == 1
    {
        said.push(char::from(one[0]));
    }
}

/// One is held before each of its steps while another comes and gets as far as it can: the first one comes to its end, the other
/// one waits, which it says, and moves nothing, and nothing is said to have been stopped. What the first one writes in the end
/// is not written over.
#[test]
fn another_that_comes_while_data_is_taken_waits() {
    another_comes(TAKE);
}

#[test]
fn another_that_comes_while_data_goes_back_waits() {
    another_comes(BACK);
}

fn another_comes(args: &[&str]) {
    if !setup::sockets() {
        return;
    }
    for other in [args, &["up"], &["down"]] {
        for step in 0.. {
            let case = format!("{args:?}, {other:?} before step {step}");
            let w = World::about_to(args);
            let second = RefCell::new(None);
            let disk = Before::step(step, || {
                let mut doze = doze(&w.sb.program(), &w.here, other).spawn().unwrap();
                let mut said = String::new();
                // Without a plan there is nothing under way: that is before the first step, or after the last.
                let under_way = Plan::of(w.new.dir()).unwrap().is_some();
                waits(&mut doze, &mut said);
                assert!(
                    !under_way || said.contains("waiting for another"),
                    "{case}: {said}"
                );
                second.replace(Some((doze, said)));
                true
            });
            assert!(w.moves(args, &disk), "{case}");
            let reached = disk.n.get() > step;
            drop(disk);
            let Some((doze, mut words)) = second.take() else {
                assert!(!reached && step > 6, "{case}");
                break;
            };
            let ran = doze.wait_with_output().unwrap();
            words.push_str(&said(&ran));
            for no in [
                "was stopped",
                "took over what",
                "put the data back",
                "not empty",
            ] {
                assert!(!words.contains(no), "{case}: {words}");
            }
            w.is_done(args, &format!("{case}: {words}"));
            // One that came after the last step started the stack, with the right data.
            if other == args {
                w.ok(&["down"]);
                w.ok(args_again(args));
                w.is_done(args, &case);
            }
        }
    }
}

/// What a person runs next: the way back is not there twice.
fn args_again<'a>(args: &'a [&'a str]) -> &'a [&'a str] {
    match args == TAKE {
        true => TAKE,
        false => &["up"],
    }
}

/// Killed before each step: nothing starts without the data, and the same command ends it.
#[test]
fn after_a_kill_at_any_step_the_same_command_ends_it() {
    if !setup::sockets() {
        return;
    }
    for args in [TAKE, BACK] {
        for step in 0.. {
            let case = format!("{args:?} killed before step {step}");
            let w = World::about_to(args);
            if w.moves(args, &Before::step(step, || false)) {
                assert!(step > 6, "{case}");
                break;
            }
            let whole = Plan::of(w.new.dir()).unwrap().is_none();
            if !whole {
                let up = w.run(Terminals::default(), &["up"]);
                assert_ne!(up.code, 0, "{case}: {}", up.stderr);
                assert!(up.stderr.contains(args[1]), "{case}: {}", up.stderr);
            }
            w.ok(args);
            w.is_done(args, &case);
        }
    }
}

/// The folder that was set aside is deleted by hand: what is said of the stack's start is so.
#[test]
fn data_set_aside_that_is_gone_is_not_said_to_be_back() {
    if !setup::sockets() {
        return;
    }
    let w = world();
    has(&w.new, "own");
    let none = Terminals::default();
    let take = w.run(none, &["up", "--take-data"]);
    assert_eq!(take.code, 0, "{}", take.stderr);
    assert_eq!(w.run(none, &["down"]).code, 0);
    let aside = moved::taken(w.new.dir()).unwrap().aside.unwrap();
    std::fs::remove_dir_all(&aside).unwrap();
    let back = w.run(none, &["up", "--give-data-back"]);
    assert_eq!(back.code, 0, "{}", back.stderr);
    assert!(holds(&w.old, "mine") && !holds(&w.new, "own"));
    let said = back.stderr.replace(['\n', ' '], "");
    assert!(said.contains("whatwasherebeforeisnotin"), "{}", back.stderr);
}
