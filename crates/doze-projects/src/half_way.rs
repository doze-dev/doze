//! Data that goes from one state folder to another takes several steps, and each may be the last: the disk is full, the
//! machine goes off. So all of it is written down first, in `<slug>.moving` beside the project's state folder, and the same
//! command, said again, goes on from wherever it stopped.
//!
//! | | the data | the project's own, if it had any | then the records |
//! |---|---|---|---|
//! | [`Kind::Take`] | old folder → this one, second | this one → set aside, first | this one: where it was |
//! | [`Kind::GiveBack`] | this one → old folder, first | set aside → this one, second | both: as before |
//!
//! Each folder that moves has a note in it of which it is (`run/doze.moving`), written before the first of them moves. So where it
//! stopped is seen, not remembered: a folder that a command made meanwhile in the place of one has no note. While the plan is
//! there nothing starts the project ([`Plan::of`]), or it would start empty.
//!
//! Where the stack's name in doze.hcl goes with the data, that is done before the first folder moves, both ways: a take
//! writes it, and a way back takes it out again. It is seen in the file whether that is done ([`Disk::line`]).
//!
//! Between two renames the project's state folder is not there, and whoever wants its lock makes it anew: that one is set aside,
//! and the rename tried again (`Plan::go`). Who has such a lock looks whether a move is under way ([`is_moving`]).
//!
//! A step that fails is undone with those before it; where that fails too the plan stays, and says where everything is.

use crate::legacy;
use crate::moved::{self, Taken, Wrote};
use crate::moves::{self, Held};
use crate::{Project, StackKey};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// How long a rename is tried again while others make a folder in its place.
const IN_THE_WAY: std::time::Duration = std::time::Duration::from_secs(5);

/// The plan's file: the project's slug, which has no dot in it, and this.
const PLAN: &str = ".moving";
/// Of a folder that moves: the plan it is of, and which one it is.
const MARK: &str = "run/doze.moving";

/// What a person asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Take,
    GiveBack,
}

impl Kind {
    /// The flag of `doze up`.
    #[must_use]
    pub fn flag(self) -> &'static str {
        match self {
            Kind::Take => "--take-data",
            Kind::GiveBack => "--give-data-back",
        }
    }
}

/// Which folder it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum What {
    Data,
    Own,
}

impl What {
    fn word(self) -> &'static str {
        match self {
            What::Data => "data",
            What::Own => "own",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Move {
    what: What,
    from: PathBuf,
    to: PathBuf,
}

/// All that is to be done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub kind: Kind,
    /// Of this plan alone: a note that an earlier one left is not taken for its.
    id: String,
    /// In their order.
    moves: Vec<Move>,
    /// The project's state folder, its doze.hcl, and its stack's name.
    here: PathBuf,
    config: PathBuf,
    stack: String,
    taken: Taken,
    /// The file with the stack's name in it, when that changes ([`Taken::wrote`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<PathBuf>,
    /// It was read, so an earlier command wrote it down and this one goes on with it.
    #[serde(skip)]
    was_there: bool,
}

/// The project whose data changes.
#[derive(Debug, Clone, Copy)]
pub struct Of<'a> {
    /// Its state folder.
    pub dir: &'a Path,
    /// Its doze.hcl.
    pub config: &'a Path,
    /// Its stack's name.
    pub stack: &'a str,
}

/// It did not come to its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopped {
    /// Something is not where it was: the same command goes on. Else nothing was moved.
    pub moved: bool,
    /// Another command did it, or began something else, while this one waited for its turn: nothing was done here.
    pub meanwhile: bool,
    pub why: String,
}

/// What becomes of the line with the stack's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// It has the name that was written.
    In,
    /// It is as it was before.
    Out,
}

/// Changes the line of the file. One that is so already stays as it is; for [`Line::Out`] so does one that a person changed.
pub type Lines = fn(&Path, &Wrote, Line) -> Result<(), String>;

/// What is done to the disk.
pub trait Disk {
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// Writes a small file whole.
    fn write(&self, file: &Path, text: &[u8]) -> io::Result<()>;
    fn remove(&self, file: &Path) -> io::Result<()>;
    /// Changes the record in the state folder `dir`.
    fn record(&self, dir: &Path, change: &dyn Fn(&mut Project)) -> Result<(), crate::Error>;
    /// [`Lines`].
    fn line(&self, file: &Path, wrote: &Wrote, line: Line) -> Result<(), String>;
}

/// The computer's, with who can write a doze.hcl.
#[derive(Debug, Clone, Copy)]
pub struct RealDisk(pub Lines);

impl Disk for RealDisk {
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        doze_os::fs::rename_folder(from, to)?;
        // It is done, whatever becomes of this: the plan is there if a power cut takes it back.
        let _ = to.parent().map(crate::write::flushed_folder);
        Ok(())
    }

    fn write(&self, file: &Path, text: &[u8]) -> io::Result<()> {
        crate::write::whole(file, text)
    }

    fn remove(&self, file: &Path) -> io::Result<()> {
        match std::fs::remove_file(file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    fn record(&self, dir: &Path, change: &dyn Fn(&mut Project)) -> Result<(), crate::Error> {
        crate::update(dir, change)
    }

    fn line(&self, file: &Path, wrote: &Wrote, line: Line) -> Result<(), String> {
        (self.0)(file, wrote, line)
    }
}

/// Whether `path`, in a home's folder of projects, is a plan.
#[must_use]
pub fn is_plan(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| *e == *PLAN.trim_start_matches('.'))
        && path.is_file()
}

/// Every plan of `home` that did not come to its end.
#[must_use]
pub fn all(home: &Path) -> Vec<Plan> {
    let files = std::fs::read_dir(home.join("projects"));
    let files = files.into_iter().flatten().flatten().map(|e| e.path());
    files
        .filter(|p| is_plan(p))
        .filter_map(|p| read(&p).ok().flatten())
        .collect()
}

fn home_of(dir: &Path) -> &Path {
    dir.parent().and_then(Path::parent).unwrap_or(dir)
}

/// Whether another command moves data of the project with the state folder `dir` at this moment. A plan that nobody is at was
/// stopped.
#[must_use]
pub fn is_moving(dir: &Path) -> bool {
    file(dir).exists() && moves::is_busy(home_of(dir))
}

/// Waits until nobody moves data of the project with the state folder `dir`.
///
/// # Errors
/// They are at it for too long.
pub fn wait_for(dir: &Path) -> io::Result<()> {
    match is_moving(dir) {
        true => moves::alone(home_of(dir)).map(drop),
        false => Ok(()),
    }
}

fn file(dir: &Path) -> PathBuf {
    let slug = StackKey::new(dir).slug();
    dir.with_file_name(format!("{slug}{PLAN}"))
}

fn read(file: &Path) -> Result<Option<Plan>, String> {
    let text = match std::fs::read(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        text => text.map_err(|e| format!("{}: {e}", file.display()))?,
    };
    let plan: Plan =
        serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(Some(Plan {
        was_there: true,
        ..plan
    }))
}

impl Plan {
    /// Of the project with the state folder `dir`, what did not come to its end; `None`: nothing.
    ///
    /// # Errors
    /// It is there and does not read.
    pub fn of(dir: &Path) -> Result<Option<Plan>, String> {
        read(&file(dir))
    }

    /// The data of `old` goes to `here`, and what is there is set aside.
    #[must_use]
    pub fn take(old: &Project, here: Of<'_>) -> Plan {
        let has = here.dir.exists() && !legacy::is_bare(&StackKey::new(here.dir));
        let aside = has.then(|| legacy::free_aside(here.dir));
        let own = aside.iter().map(|to| Move {
            what: What::Own,
            from: here.dir.to_path_buf(),
            to: to.clone(),
        });
        let data = Move {
            what: What::Data,
            from: old.dir().to_path_buf(),
            to: here.dir.to_path_buf(),
        };
        let moves = own.chain([data]).collect();
        Plan::new(Kind::Take, here, moves, Taken::of(old, aside.clone()))
    }

    /// It, with what is written in `file` for it, or taken out again.
    #[must_use]
    pub fn having(mut self, line: Option<(PathBuf, Wrote)>) -> Plan {
        if let Some((file, wrote)) = line {
            self.file = Some(file);
            self.taken.wrote = Some(wrote);
        }
        self
    }

    /// The file whose line with the stack's name changes, and what is written there, or taken out again.
    #[must_use]
    pub fn line(&self) -> Option<(&Path, &Wrote)> {
        Some((self.file.as_deref()?, self.taken.wrote.as_ref()?))
    }

    /// The stack's name when all of it is done.
    #[must_use]
    pub fn stack(&self) -> &str {
        &self.stack
    }

    /// The data that `here` took over goes back, and what was set aside for it.
    #[must_use]
    pub fn give_back(taken: Taken, here: Of<'_>) -> Plan {
        let data = Move {
            what: What::Data,
            from: here.dir.to_path_buf(),
            to: taken.state.clone(),
        };
        let aside = taken.aside.iter().filter(|a| a.is_dir());
        let own = aside.map(|from| Move {
            what: What::Own,
            from: from.clone(),
            to: here.dir.to_path_buf(),
        });
        let moves = std::iter::once(data).chain(own).collect();
        Plan::new(Kind::GiveBack, here, moves, taken)
    }

    fn new(kind: Kind, here: Of<'_>, moves: Vec<Move>, taken: Taken) -> Plan {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let now = now.map_or(0, |d| d.as_nanos());
        Plan {
            kind,
            id: format!("{}-{now}", std::process::id()),
            moves,
            here: here.dir.to_path_buf(),
            config: here.config.to_path_buf(),
            stack: here.stack.to_owned(),
            taken,
            file: None,
            was_there: false,
        }
    }

    /// The state folder that the data was in first.
    #[must_use]
    pub fn old(&self) -> &Path {
        &self.taken.state
    }

    /// Where what the project had itself was set aside; `None`: it had nothing.
    #[must_use]
    pub fn aside(&self) -> Option<&Path> {
        self.taken.aside.as_deref()
    }

    /// Whether the project starts with what it had itself: when the data went back, that may be gone from where it was set
    /// aside.
    #[must_use]
    pub fn has_own(&self) -> bool {
        self.moves.iter().any(|m| m.what == What::Own)
    }

    /// The project's folder.
    #[must_use]
    pub fn project(&self) -> &Path {
        self.config.parent().unwrap_or(&self.config)
    }

    /// Whether a folder of it is `dir`.
    #[must_use]
    pub fn names(&self, dir: &Path) -> bool {
        self.moves.iter().any(|m| m.from == dir || m.to == dir)
    }

    /// Where that is now which the stack starts with when all of it is done; one that is not there: with nothing.
    #[must_use]
    pub fn starts_with(&self) -> PathBuf {
        let what = match self.kind {
            Kind::Take => What::Data,
            Kind::GiveBack => What::Own,
        };
        let its = self.moves.iter().find(|m| m.what == what);
        match its {
            Some(m) => self.place(m).to_path_buf(),
            None if self.has_moved() => self.here.clone(),
            None => self.taken.state.clone(),
        }
    }

    /// The state folders that are there and go somewhere.
    #[must_use]
    pub fn folders(&self) -> Vec<PathBuf> {
        let places = self.moves.iter().map(|m| self.place(m).to_path_buf());
        places.filter(|p| p.is_dir()).collect()
    }

    fn place<'m>(&self, m: &'m Move) -> &'m Path {
        if self.is(&m.to, m.what) {
            &m.to
        } else {
            &m.from
        }
    }

    fn is(&self, dir: &Path, what: What) -> bool {
        std::fs::read_to_string(dir.join(MARK)).is_ok_and(|said| said == self.mark(what))
    }

    fn mark(&self, what: What) -> String {
        format!("{} {}\n", self.id, what.word())
    }

    fn done(&self, m: &Move) -> bool {
        self.is(&m.to, m.what)
    }

    /// Something is not where it was.
    #[must_use]
    pub fn has_moved(&self) -> bool {
        self.moves.iter().any(|m| self.done(m))
    }

    /// It is written down, nothing has moved, and a folder that was to is not there any more: no command ends it. That folder,
    /// and the plan's file, which may be deleted: every other folder is where it was.
    #[must_use]
    pub fn hopeless(&self) -> Option<(PathBuf, PathBuf)> {
        let file = file(&self.here);
        if self.has_moved() || !file.exists() {
            return None;
        }
        let gone = self.moves.iter().find(|m| !m.from.is_dir())?;
        Some((gone.from.clone(), file))
    }

    /// The plan's file. While nothing has moved it may be deleted: every folder is where it was.
    #[must_use]
    pub fn file(&self) -> PathBuf {
        file(&self.here)
    }

    /// Where everything is, for a person.
    #[must_use]
    pub fn places(&self) -> String {
        let one = |m: &Move| {
            let what = match m.what {
                What::Data => "the data of the other folder",
                What::Own => "what this project had itself",
            };
            format!("{what} is in {}", doze_os::fs::shown(self.place(m)))
        };
        let all: Vec<String> = self.moves.iter().map(one).collect();
        all.join(", and ")
    }

    /// Does what is left to do. Nothing may run from any of its folders, whose locks are held as far as [`crate::moves`] says;
    /// `ctl`: those whose stack lock the caller holds, which it gives (`given`). What is held after it is returned.
    ///
    /// # Errors
    /// What stood in the way, and whether anything is elsewhere now.
    pub fn run(&self, disk: &dyn Disk, ctl: &[&Path], given: Held) -> Result<Held, Stopped> {
        let _alone =
            moves::alone(home_of(&self.here)).map_err(|why| self.stopped(why.to_string()))?;
        // Who had the turn before may have come to the end of this very plan. Its folders are there again then, made by
        // whoever looks at them, so nothing else shows that it is done.
        let there = Plan::of(&self.here).map_err(|why| self.stopped(why))?;
        if there.map(|p| p.id) != self.was_there.then(|| self.id.clone()) {
            return Err(Stopped {
                meanwhile: true,
                ..self.stopped("another doze did it meanwhile".to_owned())
            });
        }
        let mut held = given;
        self.hold(ctl, &mut held).map_err(|why| self.stopped(why))?;
        if !self.has_moved() {
            if let Some(m) = self.moves.iter().find(|m| !m.from.is_dir()) {
                let from = doze_os::fs::shown(&m.from);
                // An earlier command may have come that far.
                let _ = self.lines(disk, false);
                return Err(self.stopped(format!("{from} is not there")));
            }
            self.write_down(disk).map_err(|e| {
                let _ = disk.remove(&file(&self.here));
                self.stopped(format!("it could not be written down first: {e}"))
            })?;
        }
        if let Err(why) = self.lines(disk, true) {
            self.undo(disk);
            return Err(self.stopped(why));
        }
        // Not before the plan is there: who has the locks after this sees it, and starts nothing.
        held.before_rename();
        for m in &self.moves {
            if self.done(m) {
                continue;
            }
            if let Err(why) = self.go(disk, m.what, &m.from, &m.to) {
                self.undo(disk);
                return Err(self.stopped(why));
            }
        }
        self.records(disk)
            .and_then(|()| disk.remove(&file(&self.here)).map_err(|e| e.to_string()))
            .map_err(|why| self.stopped(why))?;
        for m in &self.moves {
            let _ = disk.remove(&m.to.join(MARK));
        }
        Ok(held)
    }

    /// The stack's name in its file as it is when all is `done`, or as it was.
    fn lines(&self, disk: &dyn Disk, done: bool) -> Result<(), String> {
        let line = match (self.kind, done) {
            (Kind::Take, true) | (Kind::GiveBack, false) => Line::In,
            _ => Line::Out,
        };
        let its = self.line();
        its.map_or(Ok(()), |(file, wrote)| disk.line(file, wrote, line))
    }

    fn stopped(&self, why: String) -> Stopped {
        Stopped {
            moved: self.has_moved(),
            meanwhile: false,
            why,
        }
    }

    fn hold(&self, ctl: &[&Path], all: &mut Held) -> Result<(), String> {
        for dir in self.folders() {
            let held = legacy::hold(&StackKey::new(&dir), ctl.contains(&dir.as_path()));
            all.add(held.map_err(|why| why.line())?);
        }
        Ok(())
    }

    /// The plan, and in each folder which it is.
    fn write_down(&self, disk: &dyn Disk) -> io::Result<()> {
        disk.write(&file(&self.here), &serde_json::to_vec_pretty(self)?)?;
        for m in &self.moves {
            doze_os::fs::create_private(&m.from.join("run"))?;
            disk.write(&m.from.join(MARK), self.mark(m.what).as_bytes())?;
        }
        Ok(())
    }

    fn go(&self, disk: &dyn Disk, what: What, from: &Path, to: &Path) -> Result<(), String> {
        let shown = doze_os::fs::shown;
        if !self.is(from, what) {
            return Err(format!("{} is not what it was", shown(from)));
        }
        let failed = |e: io::Error| format!("moving {} to {}: {e}", shown(from), shown(to));
        let until = std::time::Instant::now() + IN_THE_WAY;
        loop {
            if to.exists() {
                // What a command that looked at the project made: a lock, a record. It is not deleted either.
                let marked = [What::Data, What::Own].iter().any(|w| self.is(to, *w));
                if marked || !legacy::only_run(&StackKey::new(to)) {
                    return Err(format!(
                        "{} has something in it that is not of this: move that away first",
                        shown(to)
                    ));
                }
                let aside = legacy::free_aside(to);
                disk.rename(to, &aside)
                    .map_err(|e| format!("moving {} to {}: {e}", shown(to), shown(&aside)))?;
            }
            match disk.rename(from, to) {
                // Somebody made it in between.
                Err(_) if to.exists() && from.exists() && std::time::Instant::now() < until => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                done => return done.map_err(failed),
            }
        }
    }

    /// Everything back where it was, and the plan gone; what cannot be stays where the plan says.
    fn undo(&self, disk: &dyn Disk) {
        for m in self.moves.iter().rev().filter(|m| self.done(m)) {
            if self.go(disk, m.what, &m.to, &m.from).is_err() {
                return;
            }
        }
        if self.lines(disk, false).is_ok() {
            let _ = disk.remove(&file(&self.here));
        }
    }

    /// What the records say of where everything is now. Written again it says the same.
    fn records(&self, disk: &dyn Disk) -> Result<(), String> {
        let unwritten =
            |e: crate::Error| format!("could not write down which data the stack starts with: {e}");
        let here = |name: &str, p: &mut Project| {
            p.is_at(&self.config);
            name.clone_into(&mut p.name);
        };
        let (dir, taken) = (&self.here, &self.taken);
        match self.kind {
            Kind::Take => disk.record(dir, &|p| {
                // The name is what the containers it has are called after.
                here(&taken.name, p);
                moved::note_taken(p, taken);
            }),
            Kind::GiveBack => disk
                .record(&taken.state, &|p| taken.undo(p))
                .and_then(|()| {
                    disk.record(dir, &|p| {
                        here(&self.stack, p);
                        moved::note_left(p, &taken.state);
                    })
                }),
        }
        .map_err(unwritten)
    }
}

#[cfg(test)]
#[path = "half_way_tests.rs"]
mod tests;

/// The same, as it has to go on Windows: none of doze's own locks is open in a folder that moves.
#[cfg(test)]
#[allow(clippy::duplicate_mod)]
#[path = "half_way_tests.rs"]
mod tests_as_windows;
