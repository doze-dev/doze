//! A project whose folder was moved or renamed. Its state folder is named after where doze.hcl is, so what it kept
//! under the old name (`$DATA`, the modules' data, what is known of its containers) is still there, and the project would
//! start empty beside it. This finds the old one, so that a person says which data it starts with
//! ([`crate::half_way`] moves it), and tells it from a copy, which has data of its own:
//!
//! | What is found under the doze home                                                | It is        |
//! |----------------------------------------------------------------------------------|--------------|
//! | a record of this very folder, under another path (its number on the disk says so) | [`How::Moved`] |
//! | a record whose path leads to this very folder, and led to another one when it was written, or may have (a link that points elsewhere now, another checkout in its place) | [`How::Led`] |
//! | a record that was of this very folder, and is of another one now that has its old path (a new clone, most often) | [`How::Used`] |
//! | a record of a stack of this name, whose folder is gone, or has something else in its place (its path gives another name than its state folder has) | [`How::Named`] |
//! | a record whose folder is gone, with the same blocks, and with no number or one of another disk: folder and stack were renamed together | [`How::Perhaps`] |
//! | a record of a stack of this name, whose folder is there                          | [`How::Copied`] |
//!
//! One without any data is not found: nothing is at stake. For the first two what doze notes of a container's volumes
//! ([`NOTES`]) counts too ([`at_stake`]). For a guess it does not: the data is in the containers engine, under the stack's
//! name, and there for this project wherever its folder is. Only when the stack has another name now would its containers
//! start empty ([`kept`]). Only the first is sure. A script that checks a project out into a
//! new folder each time, and deletes it after, looks as the second or the third.

use crate::legacy;
use crate::paths::{config_root, real};
use crate::record::Raw;
use crate::{Project, StackKey};
use doze_order::Order;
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
/// The record's field with the numbers of the folders it was of before, the last one last.
const EARLIER: &str = "earlier_folder_ids";
/// So many of them are kept, for a path that a script clones to each time has a new one every time: the first ones, whose data
/// it was, and the last.
const EARLIER_KEPT: usize = 32;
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
    Led,
    Used,
    Named,
    Perhaps,
    Copied,
}

impl How {
    /// It is this project.
    #[must_use]
    pub fn sure(self) -> bool {
        self == How::Moved
    }

    /// The project does not start beside that data unasked, whoever starts it.
    #[must_use]
    pub fn stops(self) -> bool {
        matches!(self, How::Moved | How::Led | How::Used)
    }
}

/// The projects of `home` whose data `here` may be missing: those with files before those with doze's notes alone, the surest
/// first, then the one used last.
pub fn all_before(home: &Path, here: Here<'_>) -> Vec<(Project, How)> {
    // One with a state folder in a place of its own (`data_dir`) has it there wherever the project is.
    if here.dir.parent() != Some(home.join("projects").as_path()) {
        return Vec::new();
    }
    let folder = real(&config_root(here.config));
    let id = folder_id(&folder);
    let mut found: Vec<(Project, How)> = crate::list(home)
        .into_iter()
        .filter(|p| p.dir() != here.dir)
        .filter_map(|p| judge(&p, here, &folder, id.as_deref()).map(|how| (p, how)))
        .filter(|(p, how)| !at_stake(p, here.stack, *how).is_empty())
        .collect();
    // A copy's original last; files before notes alone, for those can be lost.
    let rank = |(p, how): &(Project, How)| {
        let notes = kept(p, here.stack).is_empty();
        (*how == How::Copied, notes, *how as u8)
    };
    found.order_by_key(rank);
    found
}

/// What `p` is to `here`, in the folder `folder` with the number `id`.
fn judge(p: &Project, here: Here<'_>, folder: &Path, id: Option<&str>) -> Option<How> {
    let its = number_in(p);
    let config = Path::new(&p.config);
    let theirs = config_root(config);
    let key = StackKey::new(p.dir());
    let by_path = config.is_absolute() && real(&theirs) == folder;
    let old_name = by_path && legacy::named_after(&key, &theirs);
    // Another stack of the same folder, with a place of its own for its state.
    if by_path && !old_name && config.is_file() && config.file_name() != here.config.file_name() {
        return None;
    }
    if its.is_some() && its.as_deref() == id {
        return Some(How::Moved);
    }
    // Not of one with the path of this folder: whatever was here meanwhile, it is the one that starts here.
    if !by_path && was_of(p, id) {
        return Some(How::Used);
    }
    if by_path {
        let same = old_name && legacy::certain(p, folder);
        return Some(if same { How::Moved } else { How::Led });
    }
    let named = !here.stack.is_empty() && p.name == here.stack;
    // Something else is in its place, when it is not gone.
    if named && (gone(&p.config) || theirs.is_dir() && !legacy::still_there(p)) {
        return Some(How::Named);
    }
    // On the same disk the number would have come along.
    if gone(&p.config) && (its.is_none() || other_disk(&theirs, folder)) {
        let had = kept(p, here.stack);
        let same = !had.is_empty() && had.iter().all(|b| here.blocks.contains(b));
        return same.then_some(How::Perhaps);
    }
    (named && theirs.is_dir()).then_some(How::Copied)
}

/// Whether the project ran where it is now: then it has data of its own here. `doze run`, `wake`, `env` and `shell` start it
/// too, and only `up` notes when.
pub fn ran_here(dir: &Path) -> bool {
    let up = crate::load(dir).is_ok_and(|p| p.is_some_and(|p| p.last_up.is_some()));
    up || !blocks(dir, &|_| false).is_empty()
}

/// Notes in the record `p` which folder it is of, so that it is found again wherever that goes. Another one that it was of
/// before had data in it, and may be somewhere else now: that one's number is kept.
pub fn note_folder(p: &mut Project, config: &Path) {
    let Some(id) = folder_id(&real(&config_root(config))) else {
        return;
    };
    let was = text(p, FOLDER).filter(|was| *was != id);
    let mut earlier = listed(p, EARLIER);
    earlier.retain(|one| *one != id && Some(one) != was.as_ref());
    earlier.extend(was);
    while earlier.len() > EARLIER_KEPT {
        earlier.remove(EARLIER_KEPT / 2);
    }
    list(p, EARLIER, &earlier);
    put(p, FOLDER, &id);
}

/// Whether the record `p` was of the folder with doze.hcl `config`, and is another one's now.
#[must_use]
pub fn is_anothers_now(p: &Project, config: &Path) -> bool {
    was_of(p, folder_id(&real(&config_root(config))).as_deref())
}

fn was_of(p: &Project, id: Option<&str>) -> bool {
    id.is_some_and(|id| listed(p, EARLIER).iter().any(|one| one == id))
}

/// Notes in the record `p` that a person let it start without what is in the state folder `old`, besides those it was said of
/// before.
pub fn note_left(p: &mut Project, old: &Path) {
    add(p, LEFT, old);
}

/// Adds the state folder `old` to those in the field `key` of the record `p`.
fn add(p: &mut Project, key: &str, old: &Path) {
    let mut all = listed(p, key);
    let old = old.to_string_lossy();
    if !all.iter().any(|one| *one == *old) {
        all.push(old.into_owned());
    }
    list(p, key, &all);
}

/// Has `all` in the field `key` of the record `p`; without any there is no such field.
fn list(p: &mut Project, key: &str, all: &[String]) {
    let json = match all {
        [] => {
            p.extra.remove(key);
            return;
        }
        // As a doze from before there could be more reads it.
        [one] => serde_json::to_vec(one),
        all => serde_json::to_vec(all),
    };
    if let Ok(json) = json {
        p.extra.insert(key.to_owned(), Raw(json));
    }
}

fn listed(p: &Project, key: &str) -> Vec<String> {
    let one = text(p, key).map(|one| vec![one]);
    let raw = p.extra.get(key);
    one.or_else(|| serde_json::from_slice(raw?.bytes()).ok())
        .unwrap_or_default()
}

/// Whether a person let the project of the state folder `dir` start without what is in `old`.
pub fn left(dir: &Path, old: &Path) -> bool {
    says(dir, LEFT, old)
}

fn says(dir: &Path, key: &str, old: &Path) -> bool {
    let record = crate::load(dir).ok().flatten();
    let old = old.to_string_lossy();
    record.is_some_and(|p| listed(&p, key).iter().any(|one| **one == *old))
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
    /// Those of the folders it was of before that.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<String>,
    /// Where what was here before is.
    #[serde(default)]
    pub aside: Option<PathBuf>,
    /// What was written in doze.hcl for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrote: Option<Wrote>,
}

/// The stack's name that doze wrote in doze.hcl: the containers whose data was taken over are called after it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wrote {
    pub name: String,
    /// What it said before, as it stood in the file; `None`: nothing.
    pub before: Option<String>,
    /// All that was put in where it said nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<String>,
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
            earlier: listed(old, EARLIER),
            aside,
            wrote: None,
        }
    }

    /// The record `p` as it was before.
    pub fn undo(&self, p: &mut Project) {
        p.config.clone_from(&self.config);
        p.name.clone_from(&self.name);
        p.extra.remove(TAKEN);
        p.extra.remove(FOLDER);
        list(p, EARLIER, &self.earlier);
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
    add(p, FOUND, old);
}

/// Whether the project of the state folder `dir` started unasked without what is in `old`.
pub fn found(dir: &Path, old: &Path) -> bool {
    says(dir, FOUND, old)
}

pub(crate) fn put(p: &mut Project, key: &str, value: &str) {
    if let Ok(json) = serde_json::to_vec(value) {
        p.extra.insert(key.to_owned(), Raw(json));
    }
}

/// The number of the folder that the record `p` is of, where that was noted.
pub(crate) fn number_in(p: &Project) -> Option<String> {
    text(p, FOLDER)
}

pub(crate) fn text(p: &Project, key: &str) -> Option<String> {
    serde_json::from_slice(p.extra.get(key)?.bytes()).ok()
}

/// The folder's number on its disk and when it was made: a move keeps both, a copy has its own, and a number that is given
/// again is not given with the same time. `None`: this system or disk does not say.
pub(crate) fn folder_id(folder: &Path) -> Option<String> {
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

/// The blocks of `old`, found as `how`, that a start of the stack `stack` here would be without.
pub fn at_stake(old: &Project, stack: &str, how: How) -> Vec<String> {
    let kept = kept(old, stack);
    match how.stops() && kept.is_empty() {
        // Only doze's notes of containers.
        true => held_in(old.dir()),
        false => kept,
    }
}

/// The folder that the record of one that is [`How::Led`] was written in, as far as its state folder says: that is named after
/// it. `None`: an older doze gave that name, after the path, or a person did (`data_dir`).
pub fn led_to(p: &Project) -> Option<String> {
    let key = StackKey::new(p.dir());
    let named = legacy::named_after(&key, &config_root(Path::new(&p.config)));
    let slug = key.slug();
    let (name, hash) = slug.rsplit_once('-')?;
    let hashed = hash.len() == 8 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    (hashed && !named).then(|| name.to_owned())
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
