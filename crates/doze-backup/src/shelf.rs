//! Where the backups of a project are: `<doze home>/backups/<stack>/`, by its stack's name, so that a fresh clone in
//! another folder finds them; and which is which, by their names.
//!
//! | Name                                  | What                                                                |
//! |---------------------------------------|---------------------------------------------------------------------|
//! | `2026-12-26-141502.tar`               | a backup somebody asked for; kept until somebody deletes it         |
//! | `before-restore-2026-12-26-150010.tar`| what a restore replaced; kept until somebody deletes it, for it may be the only copy |
//! | `replacing-2026-12-26-150010.tar`     | the same while that restore is not done: no way back yet, for nothing was replaced or it is put back; gone once no restore needs it |
//! | `….tar.part`                          | one being written, or left by a doze that was killed                |
//! | `restoring.lock`                      | held by whoever restores a project of that name                     |
//!
//! Two folders may have one stack name (a clone beside another). What a restore replaced is the way back of its own
//! folder alone, which the manifest's word for the folder tells.

use crate::manifest::Manifest;
use crate::note;
use crate::opened::Opened;
use crate::settled;
use crate::written::{self, Written};
use doze_order::Order;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

const BEFORE: &str = "before-restore-";
const REPLACING: &str = "replacing-";

/// The folder of the backups of the stack `stack`.
#[must_use]
pub fn folder(home: &Path, stack: &str) -> PathBuf {
    home.join("backups").join(stack)
}

/// It made, for this person alone, and what a killed doze left in it gone.
///
/// # Errors
/// It cannot be made.
pub fn made(home: &Path, stack: &str) -> io::Result<PathBuf> {
    doze_os::fs::private_dir(&home.join("backups"))?;
    let dir = folder(home, stack);
    doze_os::fs::private_dir(&dir)?;
    for path in std::fs::read_dir(&dir)?.flatten().map(|e| e.path()) {
        if path.extension().is_some_and(|x| x == "part") && written::is_left(&path) {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(dir)
}

/// Kept until it is dropped by whoever restores a project of the stack `stack`; `None`: another does. What a restore left
/// that ended before it replaced anything, or whose old data is back, is gone then.
///
/// # Errors
/// The shelf cannot be written to.
pub fn alone(home: &Path, stack: &str) -> io::Result<Option<doze_os::fs::Lock>> {
    let dir = made(home, stack)?;
    let held = doze_os::fs::try_lock(&dir.join("restoring.lock"))?;
    // It is not known whose they are while a note does not read.
    if held.is_some()
        && let Some(needed) = note::kept(home)
    {
        for path in std::fs::read_dir(&dir)?.flatten().map(|e| e.path()) {
            let its = named(&path);
            if its.starts_with(REPLACING) && its.ends_with(".tar") && !needed.contains(&path) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    Ok(held)
}

fn named(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// What the copy `kept` of the old data is called once the new is in place, and it is the way back.
fn way_back(kept: &Path) -> PathBuf {
    match named(kept).strip_prefix(REPLACING) {
        Some(rest) => kept.with_file_name(format!("{BEFORE}{rest}")),
        None => kept.to_owned(),
    }
}

/// Where the old data is that a restore kept at `kept`, whether that is the way back by now or not; `None`: nowhere.
#[must_use]
pub fn kept_at(kept: &Path) -> Option<PathBuf> {
    let all = [kept.to_owned(), way_back(kept)];
    all.into_iter().find(|p| p.exists())
}

/// The restore that kept the old data at `kept` is done: that is the way back from now on.
///
/// # Errors
/// It cannot be renamed.
pub(crate) fn is_way_back(kept: &Path) -> io::Result<()> {
    let to = way_back(kept);
    if to == *kept || !kept.exists() {
        return Ok(());
    }
    std::fs::rename(kept, &to)?;
    to.parent().map_or(Ok(()), settled::folder)
}

/// Whether `path` is an unfinished backup that nobody writes any more: its name, nobody's lock, and its first entry say so.
#[must_use]
pub fn is_left(path: &Path) -> bool {
    path.to_string_lossy().ends_with(".tar.part")
        && written::is_ours(path)
        && written::is_left(path)
}

/// Why `path`, which begins as a backup does, does not read as one; `None`: it reads, or is something else. It may be the
/// only copy of its data all the same, for a newer doze or a repair.
#[must_use]
pub fn unread(path: &Path) -> Option<String> {
    let why = Opened::at(path).err()?;
    let there = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0);
    // One that may not be opened does not say what it is.
    let its = written::is_ours(path) || std::fs::File::open(path).is_err();
    let shown = format!("{} ", doze_os::fs::shown(path));
    (there && its).then(|| why.trim_start_matches(&shown).to_owned())
}

/// The stacks of which a backup is being written, or a project restored, right now.
#[must_use]
pub fn at_work(home: &Path) -> Vec<String> {
    let its = |dir: std::io::Result<std::fs::ReadDir>| dir.into_iter().flatten().flatten();
    let mut out = Vec::new();
    for stack in its(std::fs::read_dir(home.join("backups"))) {
        // A lock that cannot be looked at may be held.
        let restores = !matches!(
            doze_os::fs::held(&stack.path().join("restoring.lock")),
            Ok(false)
        );
        let mut all = its(std::fs::read_dir(stack.path())).map(|e| e.path());
        let writes =
            |p: PathBuf| p.to_string_lossy().ends_with(".tar.part") && !written::is_left(&p);
        if stack.path().is_dir() && (restores || all.any(writes)) {
            out.push(stack.file_name().to_string_lossy().into_owned());
        }
    }
    out.order();
    out
}

/// One begun in `dir`, under the first free name for `stamp`; `first`: what the name begins with.
///
/// # Errors
/// The folder cannot be written to.
pub fn begin(dir: &Path, first: &str, stamp: &str) -> io::Result<Written> {
    let mut n = 1;
    loop {
        let path = match n {
            1 => dir.join(format!("{first}{stamp}.tar")),
            n => dir.join(format!("{first}{stamp}-{n}.tar")),
        };
        let to = way_back(&path);
        if to != path && to.exists() && n < 1000 {
            n += 1;
            continue;
        }
        match Written::begin(&path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
            begun => return begun,
        }
    }
}

/// The same for what a restore is about to replace.
///
/// # Errors
/// See [`begin`].
pub fn begin_before(dir: &Path, stamp: &str) -> io::Result<Written> {
    begin(dir, REPLACING, stamp)
}

/// One that is there.
#[derive(Debug)]
pub struct Found {
    pub path: PathBuf,
    /// Its bytes on the disk.
    pub bytes: u64,
    pub before_restore: bool,
    /// Or why it is none.
    pub opened: Result<Opened, String>,
}

impl Found {
    /// It was taken of the project in the folder `project`; `None`: it does not read.
    #[must_use]
    pub fn is_of(&self, project: &Path) -> Option<bool> {
        let of = |o: &Opened| o.manifest.folder == Manifest::word_of(project);
        self.opened.as_ref().ok().map(of)
    }
}

/// Those of the stack `stack`, the newest first.
///
/// # Errors
/// The folder is there and cannot be read.
pub fn all(home: &Path, stack: &str) -> io::Result<Vec<Found>> {
    let dir = match std::fs::read_dir(folder(home, stack)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        dir => dir?,
    };
    // A restore that was killed as it was done.
    for (_, note) in note::readable(home) {
        if let Some(kept) = note.kept.filter(|_| note.placed) {
            let _ = is_way_back(&kept);
        }
    }
    let mut all = Vec::new();
    for e in dir {
        let path = e?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !name.ends_with(".tar") || name.starts_with(REPLACING) {
            continue;
        }
        all.push(Found {
            bytes: std::fs::metadata(&path).map_or(0, |m| m.len()),
            before_restore: name.starts_with(BEFORE),
            opened: Opened::at(&path),
            path,
        });
    }
    // The names begin with the time, or with one word and then the time; the second of one second ends in its number.
    let when = |f: &Found| {
        let name = f.path.file_stem().unwrap_or_default().to_string_lossy();
        let name = name.trim_start_matches(BEFORE);
        let (stamp, n) = name.split_at_checked(17).unwrap_or((name, ""));
        let n: u32 = n.trim_start_matches('-').parse().unwrap_or(1);
        (stamp.to_owned(), n)
    };
    all.order_by(|a, b| when(b).cmp(&when(a)));
    Ok(all)
}

/// What `doze restore --undo` puts back: what one restore replaced, and the blocks of it that were not put back since.
#[derive(Debug)]
pub struct ToUndo {
    pub found: Found,
    pub blocks: Vec<String>,
}

/// Which of `all` (the newest first) the next undo in the folder `project` takes: the newest that replaced one of the blocks
/// that are `wanted` and was not undone for it. What an undo replaced is none: undone in turn, no undo would ever come to
/// the restore before. One that does not read may be the one that is meant, and is taken with no blocks.
#[must_use]
pub fn to_undo(all: Vec<Found>, project: &Path, wanted: impl Fn(&str) -> bool) -> Option<ToUndo> {
    let mut undone: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let its = |f: &Found| f.before_restore && f.is_of(project) != Some(false);
    for f in all.into_iter().filter(its) {
        let blocks = f.opened.as_ref().map(|o| {
            let all = o.manifest.blocks.iter().map(|b| b.name.clone());
            (o.manifest.undid.clone(), all.collect::<Vec<_>>())
        });
        let Ok((undid, mut blocks)) = blocks else {
            return Some(ToUndo {
                found: f,
                blocks: Vec::new(),
            });
        };
        if !undid.is_empty() {
            undone.entry(undid).or_default().extend(blocks);
            continue;
        }
        if let Some(back) = undone.get(&named(&f.path)) {
            blocks.retain(|b| !back.contains(b));
        }
        if blocks.iter().any(|b| wanted(b)) {
            return Some(ToUndo { found: f, blocks });
        }
    }
    None
}

/// How many files hold what restores of the project in the folder `project` replaced, and their bytes. Nothing deletes one
/// but a person.
#[must_use]
pub fn replaced(all: &[Found], project: &Path) -> (usize, u64) {
    let its = all
        .iter()
        .filter(|f| f.before_restore && f.is_of(project) != Some(false));
    its.fold((0, 0), |(n, bytes), f| (n + 1, bytes + f.bytes))
}

#[cfg(test)]
#[path = "shelf_tests.rs"]
mod tests;
