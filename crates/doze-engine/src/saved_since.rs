//! Whether the program that runs was started from a file as it is now. A save is told of a moment after it was made, so one
//! made just before a start can be told after it, and is no reason for another.

use crate::own_files::{Changes, Print};
use crate::watch::Set;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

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
    changed: BTreeMap<PathBuf, Instant>,
    read: &Read,
    inputs: &[Set],
) -> (Changes, Vec<PathBuf>) {
    let small = changed.len() <= READ.0;
    let (mut new, mut old) = (Changes::new(), Vec::new());
    for (path, at) in changed {
        let by = if inputs.iter().any(|s| has(s, &path)) {
            read.by_tasks
        } else {
            read.by_program
        };
        let had = by.is_some_and(|by| written(&path).is_some_and(|w| w < by));
        if had {
            old.push(path);
        } else {
            let print = if small { print(&path) } else { None };
            let at = moment(&path, at);
            new.insert(path, (at, print));
        }
    }
    (new, old)
}

/// Whether a glob of `set` matches `path`.
fn has(set: &Set, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(&set.dir) else {
        return false;
    };
    let rel = rel.to_string_lossy();
    let rel = rel.replace(std::path::MAIN_SEPARATOR, "/");
    let mut globs = set.globs.iter().map(|g| crate::tasks::inputs::slashed(g));
    globs.any(|g| crate::tasks::inputs::matches(&g, &rel))
}

fn print(path: &Path) -> Print {
    let m = std::fs::metadata(path).ok()?;
    if !m.is_file() || m.len() > READ.1 {
        return None;
    }
    Some(Sha256::digest(std::fs::read(path).ok()?).into())
}

/// The latest that `path` can have been written, made or put there; of one that is gone, when its folder last changed.
/// `None`: not known.
fn written(path: &Path) -> Option<SystemTime> {
    let itself = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(_) => std::fs::metadata(path.parent()?).ok()?,
    };
    let itself = changed_at(&itself)?;
    let behind = std::fs::metadata(path).ok().and_then(|m| changed_at(&m));
    let latest = behind.map_or(itself, |b| b.max(itself));
    let late = if whole(latest) {
        Duration::from_secs(2)
    } else {
        TICK
    };
    Some(latest + late)
}

/// It is of a disk that keeps whole seconds, or every other one.
fn whole(t: SystemTime) -> bool {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .is_ok_and(|d| d.subsec_nanos() == 0)
}

/// When `path` was written, which a look saw `at` a moment later; that, where the disk does not say it to the point.
fn moment(path: &Path, at: Instant) -> Instant {
    let exact = std::fs::metadata(path).ok().and_then(|m| changed_at(&m));
    let exact = exact.filter(|t| !whole(*t));
    let ago = exact.and_then(|t| SystemTime::now().duration_since(t).ok());
    let then = ago.and_then(|ago| Instant::now().checked_sub(ago));
    then.map_or(at, |then| then.min(at))
}

/// When the file, or its name, last changed: one that is moved here keeps the time of its text.
#[cfg(unix)]
fn changed_at(m: &std::fs::Metadata) -> Option<SystemTime> {
    use std::os::unix::fs::MetadataExt;
    let since = Duration::new(m.ctime().try_into().ok()?, m.ctime_nsec().try_into().ok()?);
    SystemTime::UNIX_EPOCH.checked_add(since)
}

#[cfg(not(unix))]
fn changed_at(m: &std::fs::Metadata) -> Option<SystemTime> {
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
        let changed: BTreeMap<_, _> = names.iter().map(|f| (at(f), Instant::now())).collect();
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
        assert!(new.get(&at("new")).unwrap().1.is_some());
        // Not started so far: everything is new.
        assert_eq!(unread(changed, &Read::default(), &inputs).1.len(), 0);
    }
}
