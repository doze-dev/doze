//! What is on disk in a project's folder: whether its doze.hcl is there, when its config was last saved, its text.
//!
//! A folder may be on a network disk that answers slowly or never, so nobody reads one while they draw: the hub has
//! it read on another thread and keeps the last answer (`hub::folders`), which every page has from
//! [`crate::StackView::folder`].
#![allow(clippy::disallowed_methods, reason = "the threads of `hub::folders`")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::setup::{DOTENV, calls_env};

/// The config as last saved: the newest change among its files, and their sizes together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Stamp {
    pub saved: SystemTime,
    size: u64,
    /// What was saved last, for the words: `.env`, or `doze.hcl` for it and the files beside it.
    pub what: &'static str,
}

/// What is left of a project's folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Folder {
    /// It has a doze.hcl, or nobody has looked yet.
    #[default]
    Project,
    /// It is there without one: on another git branch, or the file was deleted.
    NoFile,
    /// It is not there.
    Gone,
}

/// The files beside doze.hcl, and the folder's own change time when they were listed.
type Listed = (SystemTime, Vec<PathBuf>);

/// One project's folder, as last read. The default is one nobody has looked at: nothing is said to be missing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OnDisk {
    /// It has been read.
    pub looked: bool,
    /// What is left of it, for the shared containers it uses.
    pub left: Folder,
    /// What of the stack's files is gone, in words; empty when its doze.hcl is there.
    pub missing: &'static str,
    /// It was asked and does not answer, said since then: the rest is what it said last.
    pub silent: Option<std::time::SystemTime>,
    /// The config as saved: `doze.hcl`, every `*.doze.hcl` and `*.auto.doze.vars` beside it, and `.env` when one of
    /// them reads it.
    pub stamp: Option<Stamp>,
    /// The folder with its links resolved, as doctor names it.
    pub real: Option<PathBuf>,
    /// Each config file's text, for the lines a mistake quotes. Read again only when a stamp has changed.
    texts: Arc<Vec<(PathBuf, String)>>,
    /// The stamp without `.env`, which `texts` were read at, and whether one of them reads `.env`.
    config: Option<Stamp>,
    dotenv: bool,
    listed: Option<Listed>,
}

/// How old a folder's change must be before its listing is kept: a file system with coarse times could otherwise
/// add a second file under the same time.
const SETTLED: Duration = Duration::from_secs(1);

/// A config file longer than this is not kept for its quotes.
const KEPT: u64 = 1 << 20;

impl OnDisk {
    /// Reads `dir`. What `was` read of it saves the listing and the texts when nothing has changed.
    #[must_use]
    pub fn read(dir: &Path, was: Option<&OnDisk>) -> OnDisk {
        crate::drawing::not_here("a project's folder is read");
        let mut out = OnDisk {
            looked: true,
            real: std::fs::canonicalize(dir).ok(),
            ..OnDisk::default()
        };
        if !dir.is_dir() {
            (out.left, out.missing) = (Folder::Gone, "the folder is gone");
            return out;
        }
        let main = dir.join("doze.hcl");
        let Ok(m) = std::fs::metadata(&main) else {
            out.missing = "doze.hcl is gone";
            if doze_projects::shared::without_file(dir) {
                out.left = Folder::NoFile;
            }
            return out;
        };
        let Ok(saved) = m.modified() else { return out };
        let config = Stamp {
            saved,
            size: m.len(),
            what: "doze.hcl",
        };
        out.listed = beside(dir, was.and_then(|w| w.listed.as_ref()));
        out.stamp_config(config, main, was);
        out.stamp_dotenv(dir);
        out
    }

    /// The stamp of the config's own files, and their texts.
    fn stamp_config(&mut self, mut at: Stamp, main: PathBuf, was: Option<&OnDisk>) {
        let mut files = vec![(main, at.size)];
        for file in self.listed.iter().flat_map(|(_, files)| files) {
            if let Ok(m) = std::fs::symlink_metadata(file)
                && let Ok(t) = m.modified()
            {
                at.saved = at.saved.max(t);
                at.size += m.len();
                files.push((file.clone(), m.len()));
            }
        }
        (self.stamp, self.config) = (Some(at), Some(at));
        match was.filter(|w| w.config == self.config && w.listed == self.listed) {
            Some(w) => (self.texts, self.dotenv) = (Arc::clone(&w.texts), w.dotenv),
            None => {
                let read = |(f, len): (PathBuf, u64)| {
                    let text = std::fs::read_to_string(&f).ok().filter(|_| len <= KEPT);
                    text.map(|t| (f, t))
                };
                let texts: Vec<_> = files.into_iter().filter_map(read).collect();
                self.dotenv = texts.iter().any(|(_, t)| calls_env(t));
                self.texts = Arc::new(texts);
            }
        }
    }

    /// `.env` counts when the config reads it. A link to it, as a git worktree has, is as old as the file it names.
    fn stamp_dotenv(&mut self, dir: &Path) {
        if let Some(at) = self.stamp.as_mut().filter(|_| self.dotenv)
            && let Ok(m) = std::fs::metadata(dir.join(DOTENV))
            && m.is_file()
            && let Ok(t) = m.modified()
        {
            at.size += m.len();
            if t > at.saved {
                (at.saved, at.what) = (t, DOTENV);
            }
        }
    }

    /// The text of the config file `path`, as last read.
    #[must_use]
    pub fn text(&self, path: &Path) -> Option<String> {
        let mut all = self.texts.iter();
        all.find(|(p, _)| p == path).map(|(_, t)| t.clone())
    }

    /// The same folder as `other`, whose links are resolved.
    #[must_use]
    pub fn is_at(&self, other: &str) -> bool {
        self.real.as_deref() == Some(Path::new(other))
    }
}

/// The `*.doze.hcl` and `*.auto.doze.vars` in `dir`. Listing a project's folder costs as much as it is large, so it is
/// listed again only once the folder itself has changed (a file added, removed or renamed).
fn beside(dir: &Path, was: Option<&Listed>) -> Option<Listed> {
    let changed = std::fs::metadata(dir).ok()?.modified().ok()?;
    let settled = changed.elapsed().is_ok_and(|age| age > SETTLED);
    if let Some((_, files)) = was.filter(|(at, _)| *at == changed && settled) {
        return Some((changed, files.clone()));
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name != "doze.hcl" && (name.ends_with(".doze.hcl") || name.ends_with(".auto.doze.vars"))
        })
        .map(|e| e.path())
        .collect();
    files.sort();
    Some((changed, files))
}

#[cfg(test)]
mod tests {
    use super::{Folder, OnDisk};
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    fn save(dir: &Path, name: &str, text: &str, secs: u64) {
        std::fs::write(dir.join(name), text).unwrap();
        let f = std::fs::File::options().write(true).open(dir.join(name));
        f.unwrap().set_modified(at(secs)).unwrap();
    }

    /// `.env` is one of the config's files when the config reads it, and then an edit to it is said by its name.
    #[test]
    fn dotenv_counts_when_the_config_reads_it() {
        let d = tempfile::tempdir().unwrap();
        let d = d.path();
        let mut was = OnDisk::default();
        let mut seen = || {
            was = OnDisk::read(d, Some(&was));
            let s = was.stamp.unwrap();
            (s.what, s.saved)
        };
        save(d, "doze.hcl", "app \"a\" {}\n", 100);
        save(d, ".env", "KEY=1\n", 200);
        assert_eq!(seen(), ("doze.hcl", at(100)));
        save(d, "doze.hcl", "x = env(\"KEY\")\n", 101);
        assert_eq!(seen(), (".env", at(200)));
        save(d, ".env", "KEY=2\n", 300);
        assert_eq!(seen(), (".env", at(300)));
        save(d, "doze.hcl", "x = env(\"KEY\")\n", 400);
        assert_eq!(seen(), ("doze.hcl", at(400)));
        save(d, "more.doze.hcl", "", 500);
        assert_eq!(seen(), ("doze.hcl", at(500)));
    }

    #[test]
    fn what_is_missing_is_said() {
        let d = tempfile::tempdir().unwrap();
        let said = |p: &Path| {
            let o = OnDisk::read(p, None);
            (o.left, o.missing)
        };
        assert_eq!(
            said(&d.path().join("no")),
            (Folder::Gone, "the folder is gone")
        );
        assert_eq!(said(d.path()), (Folder::NoFile, "doze.hcl is gone"));
        // A project may name its file otherwise: the shared containers go by any `.hcl`.
        save(d.path(), "stack.hcl", "", 1);
        assert_eq!(said(d.path()), (Folder::Project, "doze.hcl is gone"));
        save(d.path(), "doze.hcl", "a\n", 1);
        assert_eq!(said(d.path()), (Folder::Project, ""));
        let o = OnDisk::read(d.path(), None);
        assert_eq!(o.text(&d.path().join("doze.hcl")).as_deref(), Some("a\n"));
    }
}
