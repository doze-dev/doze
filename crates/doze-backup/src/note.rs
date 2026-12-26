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
//! | once it is placed                          | placed          | the new data           | the project hears of its tasks |
//! | once the project heard                     | none            | the new data           | nothing                     |

use crate::opened::Opened;
use crate::{Engine, Spot, replace};
use doze_order::Order;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    /// All of the new data is in its place.
    pub placed: bool,
    /// The project that asked: its folder and its stack.
    pub project: PathBuf,
    pub stack: String,
    /// The backup of the old data.
    pub kept: PathBuf,
    /// The places, as they are to be when the old data is put back.
    pub spots: Vec<Spot>,
    /// How each task that works on the data last ran on it, for the project's record once it is placed; `null`: it did
    /// not.
    pub tasks: BTreeMap<String, Value>,
}

/// A note this process holds.
#[derive(Debug)]
pub struct Held {
    path: PathBuf,
    lock: PathBuf,
    pub note: Note,
    _held: doze_os::fs::Lock,
}

fn folder(home: &Path) -> PathBuf {
    home.join("restores")
}

impl Held {
    /// `note` written down, before anything is replaced. `when` names it, and orders it among others.
    ///
    /// # Errors
    /// It cannot be written: nothing may be replaced.
    pub fn begin(home: &Path, when: &str, note: Note) -> Result<Held, String> {
        let dir = folder(home);
        let path = dir.join(format!("{when}-{}.json", std::process::id()));
        let lock = path.with_extension("lock");
        let failed = |e: io::Error| {
            format!(
                "{} could not be written first ({e})",
                doze_os::fs::shown(&path)
            )
        };
        doze_os::fs::private_dir(&dir).map_err(failed)?;
        let held = doze_os::fs::lock(&lock).map_err(failed)?;
        put(&path, &note).map_err(failed)?;
        Ok(Held {
            path,
            lock,
            note,
            _held: held,
        })
    }

    /// The new data is in place: from here on it is the truth.
    ///
    /// # Errors
    /// It cannot be written: the old data is still the truth, and is to be put back.
    pub fn placed(&mut self, tasks: BTreeMap<String, Value>) -> Result<(), String> {
        self.note.placed = true;
        self.note.tasks = tasks;
        if let Err(e) = put(&self.path, &self.note) {
            self.note.placed = false;
            return Err(format!(
                "{} could not be written ({e})",
                doze_os::fs::shown(&self.path)
            ));
        }
        let _ = std::fs::remove_file(&self.lock);
        Ok(())
    }

    /// The old data back in its places, and the note gone, with the backup it came from.
    ///
    /// # Errors
    /// Why it is not, for a person. The note stays, and nothing starts on the data.
    pub fn put_back(self, engine: &Engine) -> Result<(), String> {
        let from = Opened::at(&self.note.kept)?;
        replace::replace(engine, &from, &self.note.spots, &|| false).map_err(|e| e.to_string())?;
        let struck = std::fs::remove_file(&self.path);
        struck.map_err(|e| format!("{}: {e}", doze_os::fs::shown(&self.path)))?;
        let _ = std::fs::remove_file(&self.lock);
        let _ = std::fs::remove_file(&self.note.kept);
        Ok(())
    }
}

/// Each note there is, the oldest first. One that does not read is none: each is written whole or not at all.
#[must_use]
pub fn all(home: &Path) -> Vec<(PathBuf, Note)> {
    let Ok(dir) = std::fs::read_dir(folder(home)) else {
        return Vec::new();
    };
    let mut all: Vec<(PathBuf, Note)> = dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| Some((p.clone(), read(&p)?)))
        .collect();
    all.order_by(|a, b| a.0.cmp(&b.0));
    all
}

fn read(path: &Path) -> Option<Note> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Why nothing starts on a place that is `its`; `None`: nobody is replacing it.
#[must_use]
pub fn barring(home: &Path, its: impl Fn(&Spot) -> bool) -> Option<String> {
    let all = all(home);
    let (path, note) = all
        .iter()
        .find(|(_, n)| !n.placed && n.spots.iter().any(&its))?;
    if matches!(
        doze_os::fs::try_lock(&path.with_extension("lock")),
        Ok(None)
    ) {
        return Some("its data is being replaced by a `doze restore` right now".into());
    }
    Some(format!(
        "a `doze restore` of it was stopped halfway, and its old data is not put back yet: `doze restore --undo` in {} does it. The old data is whole in {}",
        doze_os::fs::shown(&note.project),
        doze_os::fs::shown(&note.kept)
    ))
}

/// Puts the old data back of each restore that was cut short and touches what is `mine`. What was put back, and why what
/// was not, each for a person.
pub fn finish(
    home: &Path,
    engine: &Engine,
    mine: impl Fn(&Note) -> bool,
    say: &mut dyn FnMut(String),
) -> Vec<Result<Note, String>> {
    let mut done = Vec::new();
    for (path, note) in all(home) {
        if note.placed || !mine(&note) {
            continue;
        }
        let lock = path.with_extension("lock");
        let Ok(Some(held)) = doze_os::fs::try_lock(&lock) else {
            continue;
        };
        // Read again under the lock: it may have been placed, or put back, a moment ago.
        let Some(note) = read(&path).filter(|n| !n.placed) else {
            continue;
        };
        say(format!(
            "a restore of {} was stopped halfway: putting its old data back",
            note.blocks().join(", ")
        ));
        let held = Held {
            path,
            lock,
            note: note.clone(),
            _held: held,
        };
        done.push(held.put_back(engine).map(|()| note.clone()).map_err(|why| {
            format!(
                "the old data of {} could not be put back: {why}. It is whole in {}, and nothing starts on what is there now",
                note.blocks().join(", "),
                doze_os::fs::shown(&note.kept)
            )
        }));
    }
    done
}

/// Somebody replaces, or puts back, what is `mine` right now.
pub fn busy(home: &Path, mine: impl Fn(&Note) -> bool) -> bool {
    let held = |p: &Path| matches!(doze_os::fs::try_lock(&p.with_extension("lock")), Ok(None));
    let all = all(home);
    all.iter().any(|(p, n)| !n.placed && mine(n) && held(p))
}

/// Takes the notes of the project in `folder` that are placed: `hear` puts what they say of its tasks into its record.
/// One it could not is left for the next time.
pub fn take_placed(home: &Path, folder: &Path, mut hear: impl FnMut(&Note) -> bool) {
    for (path, note) in all(home) {
        if note.placed && note.project == folder && hear(&note) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

impl Note {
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

/// Whole or not at all, and there after a power cut.
fn put(path: &Path, note: &Note) -> io::Result<()> {
    let new = path.with_extension("new");
    doze_os::fs::write_private(&new, b"")?;
    let mut f = File::options().write(true).open(&new)?;
    f.write_all(&serde_json::to_vec(note).map_err(io::Error::other)?)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&new, path)?;
    // Windows cannot open a folder to flush it; its file system journals what is in one.
    match path.parent() {
        Some(dir) if cfg!(unix) => File::open(dir)?.sync_all(),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[path = "note_tests.rs"]
mod tests;
