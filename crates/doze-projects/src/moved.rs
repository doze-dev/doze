//! A project whose folder was moved or renamed. Its state folder is named after where doze.hcl is, so what it kept
//! under the old name (`$DATA`, the modules' data, what is known of its containers) is still there, and the project would
//! start empty beside it. This finds the old one, so that a person says which data it starts with
//! ([`crate::half_way`] moves it), and tells it from a copy, which has data of its own:
//!
//! | What is found under the doze home                                                | It is        |
//! |----------------------------------------------------------------------------------|--------------|
//! | a record of this very folder, under another path (its number on the disk says so) | [`How::Moved`] |
//! | a record of a stack of this name, whose folder is gone                           | [`How::Named`] |
//! | a record whose folder is gone, with the same blocks, and with no number or one of another disk: folder and stack were renamed together | [`How::Perhaps`] |
//! | a record of a stack of this name, whose folder is there                          | [`How::Copied`] |
//!
//! One without any data is not found: nothing is at stake. What doze notes of a container's volumes ([`NOTES`]) is none: the
//! data is in the containers engine, under the stack's name, and there for this project wherever its folder is. Only when
//! the stack has another name now would its containers start empty ([`kept`]). Only the first is sure. A script that checks a project out into a
//! new folder each time, and deletes it after, looks as the second or the third.

use crate::paths::{config_root, real};
use crate::record::Raw;
use crate::{Project, StackKey};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What doze notes of a container's volumes, in the state folder of its block.
pub const NOTES: [&str; 3] = [
    "first-start.json",
    "kept-volumes.json",
    "last-container.json",
];

/// The record's field with the folder's number on the disk.
const FOLDER: &str = "folder_id";
/// The record's field with the state folder that a person left, to start empty.
const LEFT: &str = "left_data";
/// The record's field with the state folder that may be this project's, when it started with nobody there to ask.
const FOUND: &str = "found_data";
/// The record's field with where the data came from that a person had taken over ([`Taken`]).
const TAKEN: &str = "taken_data";

/// The project that starts.
#[derive(Debug, Clone, Copy)]
pub struct Here<'a> {
    /// Its state folder.
    pub dir: &'a Path,
    /// Its doze.hcl.
    pub config: &'a Path,
    /// Its stack's name.
    pub stack: &'a str,
    /// The names of its blocks.
    pub blocks: &'a [String],
}

/// What one found is to the project that starts (the module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Moved,
    Named,
    Perhaps,
    Copied,
}

impl How {
    /// It is this project: it does not start beside its data unasked, whoever starts it.
    #[must_use]
    pub fn sure(self) -> bool {
        self == How::Moved
    }
}

/// The project of `home` whose data `here` may be missing, the surest first, then the one used last.
pub fn before(home: &Path, here: Here<'_>) -> Option<(Project, How)> {
    // One with a state folder in a place of its own (`data_dir`) has it there wherever the project is.
    if here.dir.parent() != Some(home.join("projects").as_path()) {
        return None;
    }
    let folder = real(&config_root(here.config));
    let id = folder_id(&folder);
    let mut found: Option<(Project, How, u8)> = None;
    for p in crate::list(home) {
        if p.dir() == here.dir {
            continue;
        }
        let Some((how, sure)) = judge(&p, here, &folder, id.as_deref()) else {
            continue;
        };
        if found.as_ref().is_none_or(|(_, _, s)| sure > *s) && !kept(&p, here.stack).is_empty() {
            found = Some((p, how, sure));
        }
    }
    found.map(|(p, how, _)| (p, how))
}

/// What `p` is to `here`, in the folder `folder` with the number `id`, and how sure that is.
fn judge(p: &Project, here: Here<'_>, folder: &Path, id: Option<&str>) -> Option<(How, u8)> {
    let its = text(p, FOLDER);
    let theirs = config_root(Path::new(&p.config));
    if (its.is_some() && its.as_deref() == id) || real(&theirs) == folder {
        return Some((How::Moved, 4));
    }
    let named = !here.stack.is_empty() && p.name == here.stack;
    if named && gone(&p.config) {
        return Some((How::Named, 3));
    }
    // On the same disk the number would have come along.
    if gone(&p.config) && (its.is_none() || other_disk(&theirs, folder)) {
        let had = kept(p, here.stack);
        let same = !had.is_empty() && had.iter().all(|b| here.blocks.contains(b));
        return same.then_some((How::Perhaps, 2));
    }
    (named && theirs.is_dir()).then_some((How::Copied, 1))
}

/// Whether the project ran where it is now: then it has data of its own here. `doze run`, `wake`, `env` and `shell` start it
/// too, and only `up` notes when.
pub fn ran_here(dir: &Path) -> bool {
    let up = crate::load(dir).is_ok_and(|p| p.is_some_and(|p| p.last_up.is_some()));
    up || !blocks(dir, &|_| false).is_empty()
}

/// Notes in the record `p` which folder it is of, so that it is found again wherever that goes.
pub fn note_folder(p: &mut Project, config: &Path) {
    if let Some(id) = folder_id(&real(&config_root(config))) {
        put(p, FOLDER, &id);
    }
}

/// Notes in the record `p` that a person let it start without what is in the state folder `old`.
pub fn note_left(p: &mut Project, old: &Path) {
    put(p, LEFT, &old.to_string_lossy());
}

/// Whether a person let the project of the state folder `dir` start without what is in `old`.
pub fn left(dir: &Path, old: &Path) -> bool {
    says(dir, LEFT, old)
}

fn says(dir: &Path, key: &str, old: &Path) -> bool {
    let record = crate::load(dir).ok().flatten();
    record.and_then(|p| text(&p, key)).as_deref() == Some(&*old.to_string_lossy())
}

/// Data that was taken over from another state folder, and what puts it back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    /// The state folder it was in.
    pub state: PathBuf,
    /// The doze.hcl and the stack's name that its record had.
    pub config: String,
    pub name: String,
    /// The number of the folder it was of, when that was known.
    #[serde(default)]
    pub folder_id: Option<String>,
    /// Where what was here before is.
    #[serde(default)]
    pub aside: Option<PathBuf>,
}

impl Taken {
    /// The data of `old`; what was in its place is `aside`.
    #[must_use]
    pub fn of(old: &Project, aside: Option<PathBuf>) -> Taken {
        Taken {
            state: old.dir().to_path_buf(),
            config: old.config.clone(),
            name: old.name.clone(),
            folder_id: text(old, FOLDER),
            aside,
        }
    }

    /// The record `p` as it was before.
    pub fn undo(&self, p: &mut Project) {
        p.config.clone_from(&self.config);
        p.name.clone_from(&self.name);
        p.extra.remove(TAKEN);
        p.extra.remove(FOLDER);
        if let Some(id) = &self.folder_id {
            put(p, FOLDER, id);
        }
    }
}

/// Notes in the record `p` where its data was taken from.
pub fn note_taken(p: &mut Project, taken: &Taken) {
    if let Ok(json) = serde_json::to_vec(taken) {
        p.extra.insert(TAKEN.to_owned(), Raw(json));
    }
}

/// Where the data in the state folder `dir` was taken from; `None`: it is its own.
pub fn taken(dir: &Path) -> Option<Taken> {
    let p = crate::load(dir).ok().flatten()?;
    serde_json::from_slice(p.extra.get(TAKEN)?.bytes()).ok()
}

/// Notes in the record `p` that it started without what is in the state folder `old`, which may be its own, unasked.
pub fn note_found(p: &mut Project, old: &Path) {
    put(p, FOUND, &old.to_string_lossy());
}

/// Whether the project of the state folder `dir` started unasked without what is in `old`.
pub fn found(dir: &Path, old: &Path) -> bool {
    says(dir, FOUND, old)
}

fn put(p: &mut Project, key: &str, value: &str) {
    if let Ok(json) = serde_json::to_vec(value) {
        p.extra.insert(key.to_owned(), Raw(json));
    }
}

fn text(p: &Project, key: &str) -> Option<String> {
    serde_json::from_slice(p.extra.get(key)?.bytes()).ok()
}

/// The folder's number on its disk and when it was made: a move keeps both, a copy has its own, and a number that is given
/// again is not given with the same time. `None`: this system or disk does not say.
fn folder_id(folder: &Path) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let m = std::fs::metadata(folder).ok()?;
        let made = m.created().ok()?;
        let made = made.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some(format!("{}-{}", m.ino(), made.as_nanos()))
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
        None
    }
}

/// Whether `was`, which is not there, was on another disk than `folder`, or is on one that is away.
fn other_disk(was: &Path, folder: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let disk = |p: &Path| std::fs::metadata(p).ok().map(|m| m.dev());
        let near = was.ancestors().find_map(disk);
        !crate::away::gone(&was.to_string_lossy()) || near != disk(folder)
    }
    #[cfg(not(unix))]
    {
        let _ = (was, folder);
        true
    }
}

/// Whether the folder that `config` is in is gone. One that cannot be looked at (a disk that is not connected) may be
/// there, but nothing there says so either: it is said as not found, never as deleted.
fn gone(config: &str) -> bool {
    let path = Path::new(config);
    path.is_absolute() && !path.exists() && path.parent().is_some_and(|dir| !dir.exists())
}

/// The blocks of `old` whose data a start of the stack `stack` here would be without.
pub fn kept(old: &Project, stack: &str) -> Vec<String> {
    // Its containers are called after the name it had.
    let renamed = !old.name.is_empty() && old.name != stack;
    blocks(old.dir(), &|name| renamed && is_note(name))
}

/// The blocks that the state folder `dir` has something of, doze's notes too.
pub(crate) fn held_in(dir: &Path) -> Vec<String> {
    blocks(dir, &|_| true)
}

/// `name` is one of doze's notes, or of what did not read and was set aside.
fn is_note(name: &str) -> bool {
    NOTES.iter().any(|n| name.starts_with(n))
}

/// The blocks with a file in the state folder `dir` that is neither doze's mark that it set the block up nor its notes on a
/// container, but for the notes that `counts`.
fn blocks(dir: &Path, counts: &dyn Fn(&str) -> bool) -> Vec<String> {
    let all = std::fs::read_dir(StackKey::new(dir).dir().join("clusters"));
    let all = all.into_iter().flatten().flatten();
    all.filter(|e| holds_a_file(e.path(), counts))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

fn holds_a_file(dir: PathBuf, counts: &dyn Fn(&str) -> bool) -> bool {
    let mut left = vec![dir];
    while let Some(dir) = left.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            match e.file_type() {
                Ok(t) if t.is_dir() => left.push(e.path()),
                _ if name.starts_with(".doze-") => {}
                _ if is_note(&name) && !counts(&name) => {}
                _ => return true,
            }
        }
    }
    false
}
