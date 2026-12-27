//! Taking a folder of doze's apart without touching what is not doze's in it: each file is judged by itself, by what it is
//! and not by a list of names alone, and right before it goes. A folder goes only when nothing is left in it. A disk that is
//! mounted in it is nobody's to go through, whatever its name is.

use super::{FINDER, disks_in};
use doze_order::Order as _;
use std::io;
use std::path::{Path, PathBuf};

/// Whose something in a folder of doze's is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    /// Doze wrote this file, link or socket.
    Doze,
    /// Doze makes this folder: what is in it is judged one by one, and it goes when it is empty.
    Folder,
    /// Not shown to be doze's: it stays, and all in it.
    Theirs,
}

/// What was found, or what came of removing it.
#[derive(Debug, Default)]
pub struct Sorted {
    /// Doze's, and the empty folders among them.
    pub doze: Vec<PathBuf>,
    /// What stays, for it is not shown to be doze's.
    pub theirs: Vec<PathBuf>,
    /// What is doze's and could not be removed.
    pub left: Vec<(PathBuf, io::Error)>,
}

/// Tells whose each thing at `at` and in it is, by `judge`. Nothing is changed.
pub fn sort(at: &Path, judge: &dyn Fn(&Path) -> Whose) -> Sorted {
    all(at, judge, false)
}

/// Removes what is doze's of `at`, each file judged once more right before it goes. What proves the others goes last: a
/// name from the end of the alphabet first, a build's `.doze…` record and its `manifest.json` after all else.
pub fn remove(at: &Path, judge: &dyn Fn(&Path) -> Whose) -> Sorted {
    all(at, judge, true)
}

fn all(at: &Path, judge: &dyn Fn(&Path) -> Whose, remove: bool) -> Sorted {
    let mut out = Sorted::default();
    // A link goes as a link.
    let link = std::fs::symlink_metadata(at).is_ok_and(|m| m.is_symlink());
    let disks = if link { Ok(Vec::new()) } else { disks_in(at) };
    match disks {
        Ok(disks) if disks.is_empty() => walk(at, judge, remove, &mut out),
        Ok(disks) => {
            let judge = |at: &Path| match disks.iter().any(|d| d == at) {
                true => Whose::Theirs,
                false => judge(at),
            };
            walk(at, &judge, remove, &mut out);
        }
        // Then it may be on one.
        Err(_) => out.theirs.push(at.to_path_buf()),
    }
    out
}

fn walk(at: &Path, judge: &dyn Fn(&Path) -> Whose, remove: bool, out: &mut Sorted) {
    let meta = match std::fs::symlink_metadata(at) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(_) => return out.theirs.push(at.to_path_buf()),
    };
    let finders = at.ends_with(FINDER) && meta.is_file();
    match judge(at) {
        Whose::Doze if !meta.is_dir() => file(at, remove, out),
        _ if finders => file(at, remove, out),
        Whose::Folder if meta.is_dir() => folder(at, judge, remove, out),
        _ => out.theirs.push(at.to_path_buf()),
    }
}

fn file(at: &Path, remove: bool, out: &mut Sorted) {
    let gone = if remove {
        std::fs::remove_file(at)
    } else {
        Ok(())
    };
    match gone {
        Err(e) if e.kind() != io::ErrorKind::NotFound => out.left.push((at.to_path_buf(), e)),
        _ => out.doze.push(at.to_path_buf()),
    }
}

fn folder(at: &Path, judge: &dyn Fn(&Path) -> Whose, remove: bool, out: &mut Sorted) {
    let all: io::Result<Vec<_>> = std::fs::read_dir(at).and_then(|all| all.collect());
    let Ok(all) = all else {
        // One that cannot be looked into is not shown to be doze's.
        return out.theirs.push(at.to_path_buf());
    };
    let mut names: Vec<_> = all.into_iter().map(|e| e.file_name()).collect();
    names.order_by_key(|n| std::cmp::Reverse((*n != *"manifest.json", n.clone())));
    let before = (out.theirs.len(), out.left.len());
    for name in &names {
        walk(&at.join(name), judge, remove, out);
    }
    if !remove {
        if names.is_empty() {
            out.doze.push(at.to_path_buf());
        }
    } else if (out.theirs.len(), out.left.len()) == before {
        match std::fs::remove_dir(at) {
            Ok(()) => out.doze.push(at.to_path_buf()),
            // Something came into it meanwhile, or it went.
            Err(e) if is_empty(at) => out.left.push((at.to_path_buf(), e)),
            Err(_) => {}
        }
    }
}

fn is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut all| all.next().is_none())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// What stays keeps its folder and nothing else, and what comes while the rest goes is judged too.
    #[test]
    fn only_what_is_shown_to_be_dozes_goes() {
        let at = std::env::temp_dir().join(format!("dz-whose-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        for f in [
            "a/ours",
            "a/letter",
            "b/ours",
            "b/.DS_Store",
            "manifest.json",
        ] {
            std::fs::create_dir_all(at.join(f).parent().unwrap()).unwrap();
            std::fs::write(at.join(f), "x").unwrap();
        }
        std::fs::create_dir_all(at.join("c/theirs/deep")).unwrap();
        let judge = |p: &Path| match p.file_name().unwrap().to_str().unwrap() {
            "ours" | "manifest.json" => Whose::Doze,
            "letter" | "theirs" | "late" | FINDER => Whose::Theirs,
            _ => Whose::Folder,
        };
        let look = sort(&at, &judge);
        assert_eq!(look.doze.last(), Some(&at.join("manifest.json")));
        assert_eq!(look.theirs, [at.join("c/theirs"), at.join("a/letter")]);
        // A file put there once the first one was judged.
        let late = |p: &Path| {
            let said = judge(p);
            if p.ends_with("b/ours") {
                std::fs::write(at.join("b/late"), "x").unwrap();
            }
            said
        };
        let went = remove(&at, &late);
        assert!(went.left.is_empty(), "{went:?}");
        for stays in ["c/theirs/deep", "a/letter", "b/late"] {
            assert!(at.join(stays).exists(), "{stays}");
        }
        for goes in ["a/ours", "b/ours", "b/.DS_Store", "manifest.json"] {
            assert!(!at.join(goes).exists(), "{goes}");
        }
        // A folder is never taken for a file of doze's.
        std::fs::create_dir_all(at.join("ours/deep")).unwrap();
        assert_eq!(sort(&at.join("ours"), &judge).theirs, [at.join("ours")]);
        std::fs::remove_dir_all(&at).unwrap();
    }
}
