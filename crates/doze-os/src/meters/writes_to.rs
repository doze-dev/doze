//! Which files an app has open for writing. The system does not say who wrote a file, but it says this: a log or a
//! database that a program keeps open is the program's own.
//!
//! A file is told by its number on its disk, not by its path: one that was replaced since is another.

use super::{MOST, native::Reader};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

/// The disk of a file and its number there.
pub(super) type FileId = (u64, u64);

/// What databases put beside their file while they write (`SQLite`): a change of it is one of the file.
const BESIDE: [&str; 3] = ["-wal", "-shm", "-journal"];

/// Those of `files` that `root`, a process that it started or one of its process group has open for writing now, or
/// that are the journal of such a file. Processes and files that cannot be read count as none.
pub fn writes_to<'a>(root: u32, files: impl IntoIterator<Item = &'a Path>) -> BTreeSet<PathBuf> {
    let mut asked: BTreeMap<FileId, Vec<&Path>> = BTreeMap::new();
    for file in files {
        for it in [Some(file.to_owned()), database_of(file)] {
            let there = it.and_then(|f| std::fs::metadata(f).ok());
            if let Some(m) = there.filter(std::fs::Metadata::is_file) {
                asked.entry((m.dev(), m.ino())).or_default().push(file);
            }
        }
    }
    let mut found = BTreeSet::new();
    let Some(reader) = Reader::new().filter(|_| !asked.is_empty()) else {
        return found;
    };
    let mut todo = crate::identity::group_members(root).unwrap_or_default();
    todo.push(root);
    let mut seen = BTreeSet::new();
    while let Some(pid) = todo.pop() {
        if seen.len() == MOST || !seen.insert(pid) {
            continue;
        }
        reader.writes_to(pid, &mut |id| {
            let of = asked.get(&id).into_iter().flatten();
            found.extend(of.map(|f| f.to_path_buf()));
        });
        todo.extend(reader.children(pid));
    }
    found
}

/// The database that `file` is the journal of, by its name.
fn database_of(file: &Path) -> Option<PathBuf> {
    let name = file.file_name()?.to_str()?;
    let of = BESIDE.iter().find_map(|end| name.strip_suffix(end))?;
    (!of.is_empty()).then(|| file.with_file_name(of))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::io::{BufRead, BufReader};

    /// A shell whose child keeps one file open for writing and another for reading.
    #[test]
    fn what_a_child_has_open_for_writing_is_found() {
        let t = tempfile::tempdir().unwrap();
        for f in ["read", "closed", "x.db-wal", "x.db-journal.md"] {
            std::fs::write(t.path().join(f), "x").unwrap();
        }
        let script = "(exec 3>>app.log 4<read 5>x.db; echo x > closed; echo ready; read x); :";
        let mut sh = std::process::Command::new("/bin/sh")
            .args(["-c", script])
            .current_dir(t.path())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(sh.stdout.take().unwrap());
        out.read_line(&mut String::new()).unwrap();
        let names = [
            "app.log",
            "read",
            "closed",
            "x.db",
            "x.db-wal",
            "x.db-journal",
            "x.db-journal.md",
            "gone",
        ];
        let files: Vec<PathBuf> = names.iter().map(|f| t.path().join(f)).collect();
        let found = || writes_to(sh.id(), files.iter().map(PathBuf::as_path));
        let want = ["app.log", "x.db", "x.db-journal", "x.db-wal"].map(|f| t.path().join(f));
        assert_eq!(found().into_iter().collect::<Vec<_>>(), want);
        // Another file in its place is not the one that is open.
        std::fs::remove_file(t.path().join("app.log")).unwrap();
        std::fs::write(t.path().join("app.log"), "mine").unwrap();
        assert!(!found().contains(&t.path().join("app.log")));
        drop(sh.stdin.take());
        sh.wait().unwrap();
        assert!(writes_to(sh.id(), files.iter().map(PathBuf::as_path)).is_empty());
    }
}
