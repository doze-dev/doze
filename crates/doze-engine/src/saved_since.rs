//! Whether the program that runs was started from a file as it is now. A save is told of a moment after it was made, so one
//! made just before a start can be told after it, and is no reason for another.

use crate::own_files::{Change, Changes, Print, Sum, What};
use crate::watch::Set;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// How often a file was seen to change, and when first since the program was started.
#[derive(Debug, Clone, Default)]
pub(crate) struct Moves {
    pub(crate) first: Option<Instant>,
    /// It came, or went ([`crate::watch::One::place`]).
    pub(crate) place: Option<PathBuf>,
    pub(crate) times: usize,
}

/// How many changed files are read, and how large each may be, to see whether a start wrote what was there: something
/// generated is a few files, and a branch switch is not read.
const READ: (usize, u64) = (32, 1 << 20);

/// How much older a file's time may be than the moment of the write: Linux and Windows take it from a clock that ticks.
const TICK: Duration = Duration::from_millis(if cfg!(target_os = "macos") { 0 } else { 20 });

/// When the latest start read what it runs.
#[derive(Debug, Clone, Default)]
pub(crate) struct Read {
    /// The start began: what its tasks build is built from the files as they were after that.
    pub(crate) by_tasks: Option<SystemTime>,
    /// The program was started; `None`: it was not.
    pub(crate) by_program: Option<SystemTime>,
}

/// Of the files that `changed`, those that the start of `read` did not have as they are, with when they were written and
/// what is in them; and the others. `inputs` are those of the tasks it waits for. It reads the disk.
pub(crate) fn unread(
    changed: BTreeMap<PathBuf, Moves>,
    read: &Read,
    inputs: &[Set],
) -> (Changes, Vec<PathBuf>) {
    let small = changed.len() <= READ.0;
    let (mut new, mut old) = (Changes::new(), Vec::new());
    for (path, moves) in changed {
        let by = if inputs.iter().any(|s| s.has(&path)) {
            read.by_tasks
        } else {
            read.by_program
        };
        let had = by.is_some_and(|by| written(&path).is_some_and(|w| w < by));
        if had {
            old.push(path);
        } else {
            let print = if small { print(&path) } else { None };
            let change = change(&path, moves, What::Text(print));
            new.insert(path, change);
        }
    }
    (new, old)
}

pub(crate) fn sum(of: &[u8]) -> Sum {
    Sum(Sha256::digest(of).into())
}

fn print(path: &Path) -> Print {
    let m = std::fs::metadata(path).ok()?;
    if !m.is_file() || m.len() > READ.1 {
        return None;
    }
    Some(sum(&std::fs::read(path).ok()?))
}

/// The latest that `path` can have been written, made or put there; of one that is gone, when its folder last changed.
/// `None`: not known.
fn written(path: &Path) -> Option<SystemTime> {
    let itself = match std::fs::symlink_metadata(path) {
        Ok(m) => changed_at(&m)?,
        Err(_) => gone_since(path)?,
    };
    let behind = std::fs::metadata(path).ok().and_then(|m| changed_at(&m));
    let latest = behind.map_or(itself, |b| b.max(itself));
    let late = if whole(latest) {
        Duration::from_secs(2)
    } else {
        TICK
    };
    Some(latest + late)
}

/// When the nearest folder above `path` that is there last changed: one that is gone went no later than that.
fn gone_since(path: &Path) -> Option<SystemTime> {
    let mut above = path.ancestors().skip(1);
    let folder = above.find_map(|f| std::fs::metadata(f).ok())?;
    changed_at(&folder)
}

/// It is of a disk that keeps whole seconds, or every other one.
fn whole(t: SystemTime) -> bool {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .is_ok_and(|d| d.subsec_nanos() == 0)
}

/// The change of `path` that the looks saw as `moves`, each a moment after it was written. It is said to have been then, where
/// the disk does not say it to the point.
pub(crate) fn change(path: &Path, moves: Moves, what: What) -> Change {
    let at = moves.first.unwrap_or_else(Instant::now);
    let gone = std::fs::symlink_metadata(path).is_err();
    let time = if gone {
        gone_since(path)
    } else {
        std::fs::metadata(path).ok().and_then(|m| changed_at(&m))
    };
    let ago = time.and_then(|t| SystemTime::now().duration_since(t).ok());
    let not_before = ago.and_then(|ago| Instant::now().checked_sub(ago));
    let exact = not_before.filter(|_| !time.is_some_and(whole));
    Change {
        at: exact.map_or(at, |then| then.min(at)),
        again: moves.times > 1,
        not_before,
        place: moves.place,
        gone,
        what,
    }
}

/// When the file, or its name, last changed: one that is moved here keeps the time of its text.
#[cfg(unix)]
pub(crate) fn changed_at(m: &std::fs::Metadata) -> Option<SystemTime> {
    use std::os::unix::fs::MetadataExt;
    let since = Duration::new(m.ctime().try_into().ok()?, m.ctime_nsec().try_into().ok()?);
    SystemTime::UNIX_EPOCH.checked_add(since)
}

#[cfg(not(unix))]
pub(crate) fn changed_at(m: &std::fs::Metadata) -> Option<SystemTime> {
    Some(m.modified().ok()?.max(m.created().ok()?))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// A file is new to a program that was started before it was written, moved there or removed, whatever the time in it
    /// says; one that a task builds from is new only if it came after the start began.
    #[test]
    fn what_was_there_before_the_start_is_not_new() {
        let t = tempfile::tempdir().unwrap();
        let at = |f: &str| t.path().join(f);
        let pause = || std::thread::sleep(TICK + Duration::from_millis(30));
        for f in ["old", "moved-from", "in", "gone/x"] {
            std::fs::create_dir_all(at(f).parent().unwrap()).unwrap();
            std::fs::write(at(f), "x").unwrap();
        }
        let long_ago = SystemTime::now() - Duration::from_secs(3600);
        let moved = std::fs::File::options().write(true).open(at("moved-from"));
        moved.unwrap().set_modified(long_ago).unwrap();
        pause();
        let begun = SystemTime::now();
        pause();
        std::fs::write(at("late.in"), "x").unwrap();
        std::fs::write(at("late"), "x").unwrap();
        pause();
        let read = Read {
            by_tasks: Some(begun),
            by_program: Some(SystemTime::now()),
        };
        pause();
        std::fs::write(at("new"), "x").unwrap();
        std::fs::remove_file(at("gone/x")).unwrap();
        let mut names = vec!["old", "in", "late.in", "late", "new", "gone/x"];
        // Windows keeps both times of a file that is moved.
        if cfg!(unix) {
            std::fs::rename(at("moved-from"), at("moved")).unwrap();
            names.push("moved");
        }
        let changed: BTreeMap<_, _> = names.iter().map(|f| (at(f), Moves::default())).collect();
        let inputs = [Set {
            dir: t.path().into(),
            globs: vec!["./*.in".into(), "in".into()],
        }];
        let (new, old) = unread(changed.clone(), &read, &inputs);
        let mut want = vec![at("gone/x"), at("late.in"), at("new")];
        if cfg!(unix) {
            want.insert(2, at("moved"));
        }
        assert_eq!(new.keys().cloned().collect::<Vec<_>>(), want);
        assert_eq!(old, [at("in"), at("late"), at("old")]);
        let what = &new.get(&at("new")).unwrap().what;
        assert!(matches!(what, What::Text(Some(_))));
        // Not started so far: everything is new.
        assert_eq!(unread(changed, &Read::default(), &inputs).1.len(), 0);
    }
}
