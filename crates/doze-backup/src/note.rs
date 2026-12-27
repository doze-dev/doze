//! What a restore is replacing, on the disk from before the first of it goes: `<doze home>/restores/<when>.json`.
//!
//! While it is there and not `placed`, the data is neither the old nor the new, and nothing starts on it, in any project
//! ([`barring`]). Whoever does the restore holds `<when>.lock`. One that nobody holds was cut short: the first to see it
//! puts the old data back from the backup taken just before ([`finish`]), and then it is as if nobody had asked.
//!
//! | Cut short                                  | The note        | What is there          | Whoever comes first         |
//! |--------------------------------------------|-----------------|------------------------|-----------------------------|
//! | before it is written                       | none            | the old data           | nothing                     |
//! | while the data is replaced                 | not placed      | some old, some new     | puts all of the old back    |
//! | while the old is put back                  | not placed      | some old, some new     | puts all of the old back    |
//! | once it is placed                          | placed          | the new data           | the project hears of its tasks, and the copy of the old data is the way back (`shelf.rs`) |
//! | over another that was cut short, before that one is struck out | two, the later without old data | as the first left it | puts all of the old back, and strikes out both |
//! | once the project heard                     | none            | the new data           | nothing                     |
//!
//! The old data cannot always be put back: its file may be gone, or broken. The note then stays, and so does what it bars,
//! until a person gives the data up, block by block (`given_up.rs`): with a reset, which leaves none, or with a restore of
//! another backup over it. That restore has no old data to keep, so its own note names none (`kept`), and cut short it waits
//! for the next one.
//!
//! | The note             | What starts                                                                    |
//! |----------------------|--------------------------------------------------------------------------------|
//! | reads                | all but what it names                                                          |
//! | is a newer doze's, or does not read | nothing: it may be about anything                               |
//!
//! What lies in doze's home is written down by its place there, so that a home that was moved, or is reached by another
//! path, has its notes with it.

use crate::holder::{self, Doing, Holder};
use crate::opened::Opened;
use crate::{Engine, Place, Spot, given_up, replace, settled, shelf};
use doze_order::Order;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The shape written here. One that is higher is a newer doze's.
const FORMAT: u32 = 1;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    pub format: u32,
    /// All of the new data is in its place.
    pub placed: bool,
    /// The project that asked: its folder and its stack.
    pub project: PathBuf,
    pub stack: String,
    /// The backup of the old data; `None`: it was given up before this began.
    pub kept: Option<PathBuf>,
    /// The places, as they are to be when the old data is put back.
    pub spots: Vec<Spot>,
    /// How each task that works on the data last ran on it, for the project's record once it is placed; `null`: it did
    /// not.
    pub tasks: BTreeMap<String, Value>,
}

/// A note this process holds.
#[derive(Debug)]
pub struct Held {
    home: PathBuf,
    path: PathBuf,
    lock: PathBuf,
    pub note: Note,
    held: doze_os::fs::Lock,
}

/// What came of trying to hold a note.
pub(crate) enum Taken {
    Is(Box<Held>),
    By(Holder),
    /// It is placed, or gone.
    Over,
}

/// Why nothing starts on a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Barred {
    /// Somebody replaces what is there right now, or was stopped in the middle of it (Ctrl-Z).
    Busy(String),
    /// A restore was cut short. Another over it, or a reset, is a way out.
    CutShort(String),
    /// There is a note that this doze cannot read.
    Unread(String),
}

impl Barred {
    #[must_use]
    pub fn why(self) -> String {
        match self {
            Barred::Busy(why) | Barred::CutShort(why) | Barred::Unread(why) => why,
        }
    }
}

fn folder(home: &Path) -> PathBuf {
    home.join("restores")
}

impl Held {
    /// `note` written down, before anything is replaced. `when` names it, and orders it among others.
    ///
    /// # Errors
    /// It cannot be written: nothing may be replaced, and there is none.
    pub fn begin(home: &Path, when: &str, note: Note) -> Result<Held, String> {
        let dir = folder(home);
        let path = dir.join(format!("{when}-{}.json", std::process::id()));
        let lock = path.with_extension("lock");
        let failed = |e: io::Error| {
            let shown = doze_os::fs::shown(&path);
            format!("{shown} could not be written first ({e})")
        };
        doze_os::fs::private_dir(&dir).map_err(failed)?;
        let held = doze_os::fs::lock(&lock).map_err(failed)?;
        // Before anybody can find the note.
        let _ = held.say(&Doing::Replaces.mine());
        if let Err(e) = put(home, &path, &note) {
            // It may be there all the same, with its folder not on the disk yet.
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(&lock);
            return Err(failed(e));
        }
        Ok(Held {
            home: home.to_owned(),
            path,
            lock,
            note,
            held,
        })
    }

    /// The new data is in place: from here on it is the truth.
    ///
    /// # Errors
    /// It cannot be written: the old data is still the truth, and is to be put back.
    pub fn placed(&mut self, tasks: BTreeMap<String, Value>) -> Result<(), String> {
        let before = self.note.clone();
        self.note.placed = true;
        self.note.tasks = tasks;
        if let Err(e) = put(&self.home, &self.path, &self.note) {
            // What is there may say either by now, and while the old data is put back it must not say that it is placed.
            let says_not = put(&self.home, &self.path, &before).is_ok()
                || read(&self.home, &self.path).is_ok_and(|n| !n.placed);
            if says_not {
                self.note = before;
                let shown = doze_os::fs::shown(&self.path);
                return Err(format!("{shown} could not be written ({e})"));
            }
            // It says so and cannot be made to say otherwise: all of the new data is there, so it is true.
        }
        // Only now is the old data a way back. When this fails, whoever looks at the shelf next does it.
        if let Some(kept) = &self.note.kept {
            let _ = shelf::is_way_back(kept);
        }
        let _ = std::fs::remove_file(&self.lock);
        Ok(())
    }

    /// The places of this one are in no other note: what those would put back there was given up for this restore, or this one
    /// has to begin again.
    ///
    /// # Errors
    /// Another is held by somebody, or cannot be written. The others are then as they were, and this one is gone: it would
    /// say that there is no older data, where another still knows of some.
    pub fn takes_over(self) -> Result<Held, String> {
        let its = |s: &Spot| self.note.spots.iter().any(|m| m.place.is(&s.place));
        let over = given_up::but(&self.home, Some(&self.path), its);
        if let Err(why) = over.and_then(given_up::GivenUp::done) {
            let gone = std::fs::remove_file(&self.path);
            let _ = std::fs::remove_file(&self.lock);
            return Err(match gone {
                Ok(()) => why,
                Err(e) => format!(
                    "{why}; nothing was replaced, and {} says otherwise and cannot be removed ({e}): delete it",
                    doze_os::fs::shown(&self.path)
                ),
            });
        }
        Ok(self)
    }

    /// The note on the disk is `note`; one about no place is none.
    ///
    /// # Errors
    /// It cannot be written.
    pub(crate) fn becomes(&self, note: &Note) -> Result<(), String> {
        let done = if note.spots.is_empty() {
            let gone = std::fs::remove_file(&self.path);
            gone.and_then(|()| settled::folder(&folder(&self.home)))
                .map(|()| drop(std::fs::remove_file(&self.lock)))
        } else {
            put(&self.home, &self.path, note)
        };
        done.map_err(|e| format!("{}: {e}", doze_os::fs::shown(&self.path)))
    }

    /// The old data back in its places, and the note gone, with the backup it came from.
    ///
    /// # Errors
    /// Why it is not, for a person. The note stays, and nothing starts on the data.
    pub fn put_back(self, engine: &Engine) -> Result<(), String> {
        let Some(kept) = &self.note.kept else {
            return Err("it was given up before that restore began".into());
        };
        let from = Opened::at(kept)?;
        // All of it is what was written, before any place is emptied for it.
        for s in &self.note.spots {
            let block = from.manifest.block(&s.block);
            let part = block.and_then(|b| b.part(&s.part));
            if let Some(part) = part.filter(|p| p.file.is_some()) {
                from.check(part, &|| false)?;
            }
        }
        replace::replace(engine, &from, &self.note.spots, &|| false).map_err(|e| e.to_string())?;
        // A later restore that was to go over this one, killed before it struck this out, knows of no older data.
        given_up::has_older_data(&self.home, &self.path, &self.note.spots)?;
        let struck = std::fs::remove_file(&self.path);
        struck.map_err(|e| format!("{}: {e}", doze_os::fs::shown(&self.path)))?;
        let _ = std::fs::remove_file(&self.lock);
        let _ = std::fs::remove_file(kept);
        Ok(())
    }
}

/// Each note there is, the oldest first, or why one does not read.
#[must_use]
pub fn all(home: &Path) -> Vec<(PathBuf, Result<Note, String>)> {
    let dir = match std::fs::read_dir(folder(home)) {
        Ok(dir) => dir,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => return vec![(folder(home), Err(e.to_string()))],
    };
    let mut all: Vec<PathBuf> = dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    all.order_by(Ord::cmp);
    let mut out = Vec::new();
    for p in all {
        match read(home, &p) {
            // It was struck out a moment ago.
            Err(_) if !p.try_exists().unwrap_or(true) => {}
            note => out.push((p, note)),
        }
    }
    out
}

/// Whether `path` has a name that a note is given: when, and by which process.
#[must_use]
pub fn is_name(path: &Path) -> bool {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    !stem.is_empty() && stem.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

/// Whether `path`, called `name` in the folder of the notes, is of a restore that is over: a note that is placed, or what one
/// that was struck out left beside it.
#[must_use]
pub fn is_over(path: &Path, name: &str) -> bool {
    let (stem, kind) = name.rsplit_once('.').unwrap_or((name, ""));
    let beside = || !path.with_extension("json").exists() && holder::of(path).is_none();
    is_name(path)
        && match kind {
            "json" => read(Path::new(""), path).is_ok_and(|n| n.placed),
            "lock" | "new" => {
                beside() || is_over(&path.with_extension("json"), &format!("{stem}.json"))
            }
            _ => false,
        }
}

/// Those that read.
#[must_use]
pub fn readable(home: &Path) -> Vec<(PathBuf, Note)> {
    let all = all(home).into_iter();
    all.filter_map(|(p, n)| Some((p, n.ok()?))).collect()
}

/// The files that some restore may have to put back; `None`: a note does not read, so any may be one.
pub(crate) fn kept(home: &Path) -> Option<Vec<PathBuf>> {
    let mut out = Vec::new();
    for (_, note) in all(home) {
        out.extend(note.ok()?.kept);
    }
    Some(out)
}

fn read(home: &Path, path: &Path) -> Result<Note, String> {
    let text = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut note: Note = serde_json::from_slice(&text).map_err(|e| e.to_string())?;
    if note.format > FORMAT {
        return Err("a newer doze wrote it: `doze update`".into());
    }
    each_path(&mut note, |p| home.join(p));
    Ok(note)
}

/// `f` of every path in it. One that is nothing stays so.
fn each_path(note: &mut Note, f: impl Fn(&Path) -> PathBuf) {
    let folders = note.spots.iter_mut().filter_map(|s| match &mut s.place {
        Place::Folder(at) => Some(at),
        Place::Volume { .. } => None,
    });
    for p in folders.chain(&mut note.kept).chain([&mut note.project]) {
        if !p.as_os_str().is_empty() {
            *p = f(p);
        }
    }
}

/// `path` by its place in `home`, when it lies there.
fn placed_in(home: &Path, path: &Path) -> PathBuf {
    let its = path
        .strip_prefix(home)
        .or_else(|_| path.strip_prefix(real(home)));
    its.unwrap_or(path).to_owned()
}

/// Why nothing starts on a place that is `its`; `None`: nobody is replacing it.
#[must_use]
pub fn barring(home: &Path, its: impl Fn(&Spot) -> bool) -> Option<Barred> {
    for (path, note) in all(home) {
        let note = match note {
            Ok(n) if !n.placed && n.spots.iter().any(&its) => n,
            Ok(_) => continue,
            Err(why) => return Some(Barred::Unread(unread(&path, &why))),
        };
        return Some(match holder::of(&path.with_extension("lock")) {
            Some(who) => Barred::Busy(who.said(&note, false)),
            None => Barred::CutShort(cut_short(&note)),
        });
    }
    None
}

fn unread(path: &Path, why: &str) -> String {
    let shown = doze_os::fs::shown(path);
    format!(
        "{shown} says which data a `doze restore` was replacing, and it does not read ({why}), so nothing starts: any data may be half replaced. Once you know that yours is not, delete that file"
    )
}

/// What is so, and each way on.
fn cut_short(note: &Note) -> String {
    let project = doze_os::fs::shown(&note.project);
    let blocks = note.blocks().join(" ");
    let give_up = format!(
        "`doze restore --from <backup>` in {project} puts other data there, and `doze reset {blocks}` leaves none"
    );
    match &note.kept {
        Some(kept) => format!(
            "a `doze restore` of it was stopped halfway, and its old data is not put back yet: `doze restore --undo` in {project} does it. The old data is in {}. When it cannot be put back, {give_up}",
            doze_os::fs::shown(kept)
        ),
        None => format!(
            "a `doze restore` of it was stopped halfway, and there is no older data to go back to: {give_up}"
        ),
    }
}

/// Old data that could not be put back.
#[derive(Debug, Clone, PartialEq)]
pub struct NotBack {
    pub note: Note,
    /// For a person.
    pub why: String,
}

/// Puts the old data back of each restore that was cut short and touches what is `mine`. What was put back, and why what
/// was not, each for a person.
pub fn finish(
    home: &Path,
    engine: &Engine,
    mine: impl Fn(&Note) -> bool,
    say: &mut dyn FnMut(String),
) -> Vec<Result<Note, NotBack>> {
    let mut done = Vec::new();
    for (path, note) in readable(home) {
        if note.placed || !mine(&note) {
            continue;
        }
        let Taken::Is(held) = taken(home, &path) else {
            continue;
        };
        let _ = held.held.say(&Doing::PutsBack.mine());
        let note = held.note.clone();
        let blocks = note.blocks().join(", ");
        if note.kept.is_some() {
            say(format!(
                "a restore of {blocks} was stopped halfway: putting its old data back"
            ));
        }
        done.push(match held.put_back(engine) {
            Ok(()) => Ok(note),
            Err(why) => Err(NotBack {
                why: format!(
                    "the old data of {blocks} could not be put back: {why}. Nothing starts on what is there now: {}",
                    cut_short(&note)
                ),
                note,
            }),
        });
    }
    done
}

/// How often a note that nobody holds is tried again when somebody looks at it in that moment.
const TRIES: u32 = 1000;

/// The note at `path`, held by nobody else, as it is once it is held: it may have been placed, or put back, a moment ago.
pub(crate) fn taken(home: &Path, path: &Path) -> Taken {
    let lock = path.with_extension("lock");
    let mut tries = 0;
    let held = loop {
        // Whoever only looks is in the way for an instant, and is nobody who holds it.
        match (doze_os::fs::try_lock(&lock), holder::of(&lock)) {
            (Ok(Some(held)), _) => break held,
            (_, Some(who)) => return Taken::By(who),
            (_, None) if tries >= TRIES => return Taken::By(Holder::UNKNOWN),
            (_, None) => {}
        }
        tries += 1;
        std::thread::sleep(std::time::Duration::from_millis(1));
    };
    let Some(note) = read(home, path).ok().filter(|n| !n.placed) else {
        let _ = std::fs::remove_file(&lock);
        return Taken::Over;
    };
    Taken::Is(Box::new(Held {
        home: home.to_owned(),
        path: path.to_owned(),
        lock,
        note,
        held,
    }))
}

/// Who replaces, or puts back, what is `mine` right now, and each way on; `None`: nobody.
#[must_use]
pub fn busy(home: &Path, mine: impl Fn(&Note) -> bool) -> Option<String> {
    let all = readable(home);
    let its = all.iter().filter(|(_, n)| !n.placed && mine(n));
    let mut held = its.filter_map(|(p, n)| Some((holder::of(&p.with_extension("lock"))?, n)));
    held.next().map(|(who, n)| who.said(n, true))
}

/// Whether the old data of what is `mine` is being put back right now, by somebody who gets on with it.
#[must_use]
pub fn putting_back(home: &Path, mine: impl Fn(&Note) -> bool) -> bool {
    put_back_now(home).iter().any(mine)
}

/// The notes whose old data is being put back right now, by somebody who gets on with it.
#[must_use]
pub fn put_back_now(home: &Path) -> Vec<Note> {
    let mut all = readable(home);
    let by = |p: &Path| holder::of(&p.with_extension("lock"));
    all.retain(|(p, n)| !n.placed && by(p).is_some_and(Holder::puts_back));
    all.into_iter().map(|(_, n)| n).collect()
}

/// Takes the notes of the project in `folder` that are placed: `hear` puts what they say of its tasks into its record.
/// One it could not is left for the next time; why, for a person.
pub fn take_placed(
    home: &Path,
    folder: &Path,
    mut hear: impl FnMut(&Note) -> Result<(), String>,
) -> Vec<String> {
    let mut not = Vec::new();
    for (path, note) in readable(home) {
        if !note.placed || !note.is_of(folder) {
            continue;
        }
        // Without its note nobody knows that the old data is a way back.
        let back = |()| match &note.kept {
            Some(kept) => shelf::is_way_back(kept).map_err(|e| e.to_string()),
            None => Ok(()),
        };
        let gone = |()| std::fs::remove_file(&path).map_err(|e| e.to_string());
        if let Err(why) = hear(&note).and_then(back).and_then(gone) {
            not.push(format!(
                "which tasks ran on the restored data was not written down: {why}"
            ));
        }
    }
    not
}

impl Note {
    /// The project in `folder` asked for it. One that lies in doze's home may be written here by another path.
    #[must_use]
    pub fn is_of(&self, folder: &Path) -> bool {
        self.project == folder || real(&self.project) == real(folder)
    }

    /// The blocks it is about, each once.
    #[must_use]
    pub fn blocks(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for s in &self.spots {
            if !all.contains(&s.block) {
                all.push(s.block.clone());
            }
        }
        all
    }
}

/// `path` as the system has it, where it is there.
fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// Whole or not at all, and there after a power cut.
fn put(home: &Path, path: &Path, note: &Note) -> io::Result<()> {
    let mut note = note.clone();
    note.format = FORMAT;
    each_path(&mut note, |p| placed_in(home, p));
    let new = path.with_extension("new");
    doze_os::fs::write_private(&new, b"")?;
    let mut f = File::options().write(true).open(&new)?;
    f.write_all(&serde_json::to_vec(&note).map_err(io::Error::other)?)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&new, path)?;
    path.parent().map_or(Ok(()), settled::folder)
}

#[cfg(test)]
#[path = "note_tests.rs"]
mod tests;
