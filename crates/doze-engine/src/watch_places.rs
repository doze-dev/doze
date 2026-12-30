//! Where on the disk a glob is watched, and whether something the system tells of can matter to it. The system names
//! real paths, so everything here is one: `/tmp/x` is told as `/private/tmp/x` on a Mac.

use super::{Print, Snapshot};
use crate::tasks::inputs::{self, Walk};
use std::path::{Component, Path, PathBuf};

/// One glob on the disk, as the last look at it found it.
#[derive(Debug, Default)]
pub(super) struct Place {
    glob: String,
    /// The folder of the glob before its first wildcard, as it is matched.
    base: String,
    /// Where that is, or would be.
    start: PathBuf,
    /// The folders to watch with all that is in them, and those in them that were walked.
    pub(super) tops: Vec<PathBuf>,
    pub(super) under: Vec<PathBuf>,
    /// The nearest folder that is there, and the name in it that would lead on to `start`; `None`: it is there.
    missing: Option<(PathBuf, String)>,
    /// Folders in it that are left alone.
    skipped: Vec<PathBuf>,
    /// Links that lead to it or are in it, and what those lead to.
    linked: Vec<PathBuf>,
}

impl Place {
    /// Looks at what `glob` matches under `dir`: every file with its size and modification time, and where that was.
    pub(super) fn look(dir: &Path, glob: &str) -> (Place, Snapshot) {
        let mut walk = Walk {
            saves: true,
            ..Walk::default()
        };
        let glob = inputs::slashed(glob);
        walk.of(dir, &glob);
        let mut files = Snapshot::new();
        for p in walk.files.into_values() {
            // A pipe has another time after each read of it, which is no save.
            if let Ok(m) = std::fs::metadata(&p)
                && (m.is_file() || m.is_dir())
            {
                let print = Print {
                    size: m.len(),
                    modified: m.modified().ok(),
                    changed: crate::saved_since::changed_at(&m),
                    born: m.created().ok(),
                    folder: false,
                };
                files.insert(p, print);
            }
        }
        for at in &walk.folders {
            let m = std::fs::metadata(at).ok();
            let print = Print {
                size: 0,
                modified: None,
                // That it changed can be for a file that no glob matches, so it says nothing.
                changed: None,
                born: m.and_then(|m| m.created().ok()),
                folder: true,
            };
            files.insert(at.clone(), print);
        }
        let base = inputs::root(&glob);
        let walked = inputs::start(dir, &base);
        let mut place = Place {
            glob,
            base,
            ..Place::default()
        };
        place.start = place.find(&walked);
        place.links_to(dir);
        let real = |p: PathBuf| match p.strip_prefix(&walked) {
            Ok(rest) if rest.as_os_str().is_empty() => place.start.clone(),
            Ok(rest) => place.start.join(rest),
            Err(_) => p,
        };
        place.under = walk.folders.into_iter().map(real).collect();
        place.skipped = walk.skipped.into_iter().map(real).collect();
        for link in walk.links {
            place.leads_to(&link);
        }
        (place, files)
    }

    /// The real path of `at`, which may not be there, or be a link that is watched as itself. The nearest folder that is
    /// there is one of the tops: where it is made, or replaced, is told there.
    fn find(&mut self, at: &Path) -> PathBuf {
        let mut there = at;
        loop {
            let link = there.is_symlink() && there == at;
            if !link && let Ok(real) = std::fs::canonicalize(there) {
                let (top, whole) = match at.strip_prefix(there) {
                    Ok(rest) if !rest.as_os_str().is_empty() => (real.clone(), real.join(rest)),
                    _ => (real.clone(), real),
                };
                if top.is_dir() {
                    if let Ok(rest) = at.strip_prefix(there)
                        && let Some(next) = rest.components().next()
                    {
                        let next = next.as_os_str().to_string_lossy().into_owned();
                        self.missing = Some((top.clone(), next));
                    }
                    self.tops.push(top);
                    return whole;
                }
                if let Some(folder) = whole.parent() {
                    self.tops.push(folder.to_path_buf());
                }
                return whole;
            }
            match there.parent() {
                Some(up) if !up.as_os_str().is_empty() => there = up,
                _ => return at.to_path_buf(),
            }
        }
    }

    /// Notes the links among the folders of the base: one that is turned to another folder changes everything under it.
    fn links_to(&mut self, dir: &Path) {
        let mut at = dir.to_path_buf();
        for part in Path::new(&self.base.clone()).components() {
            at.push(part);
            if matches!(part, Component::Normal(_)) && at.is_symlink() {
                self.leads_to(&at);
            }
        }
    }

    /// Watches the link `at` itself and what it leads to.
    fn leads_to(&mut self, at: &Path) {
        if let (Some(folder), Some(name)) = (at.parent(), at.file_name())
            && let Ok(folder) = std::fs::canonicalize(folder)
        {
            self.linked.push(folder.join(name));
            self.tops.push(folder);
        }
        if let Ok(real) = std::fs::canonicalize(at) {
            let folder = if real.is_dir() {
                Some(real.as_path())
            } else {
                real.parent()
            };
            self.tops.extend(folder.map(Path::to_path_buf));
            self.linked.push(real);
        }
    }

    /// Whether something that happened to `at`, a folder or a file, can change what the glob matches.
    pub(super) fn concerns(&self, at: &Path, folder: bool) -> bool {
        let linked = |l: &PathBuf| at == l || at.parent() == Some(l);
        if self.start.starts_with(at) || self.linked.iter().any(linked) {
            return true;
        }
        if let Some((folder, name)) = &self.missing
            && at.parent() == Some(folder)
            && at
                .file_name()
                .is_some_and(|n| may_be(&n.to_string_lossy(), name))
        {
            return true;
        }
        let Ok(rest) = at.strip_prefix(&self.start) else {
            return false;
        };
        if self.skipped.iter().any(|s| at.starts_with(s) && at != s) {
            return false;
        }
        let mut name = self.base.clone();
        for part in rest.components() {
            if !name.is_empty() {
                name.push('/');
            }
            name.push_str(&part.as_os_str().to_string_lossy());
        }
        inputs::matches(&self.glob, &name) || folder && self.reaches(&name)
    }

    /// Whether the glob can match something in the folder `name`: it has more parts than that, or goes to any depth.
    fn reaches(&self, name: &str) -> bool {
        let mut parts = self.glob.split('/');
        parts.clone().any(|p| p == "**") || parts.nth(name.split('/').count()).is_some()
    }
}

/// Whether `a` and `b` may be one name to the disk, which can take upper and lower case, and an accent in one character
/// or in two, for the same. The look then asks the disk itself.
fn may_be(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || !a.is_ascii() && !b.is_ascii()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn write(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "x").unwrap();
    }

    /// What is told of a folder that a glob starts in, or could, and of what is beside it.
    #[test]
    fn only_what_a_glob_can_match_concerns_it() {
        let t = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(t.path()).unwrap();
        for f in [
            "src/a.ts",
            "src/deep/b.ts",
            "node_modules/x/i.ts",
            "env/lib/python3.13/site-packages/i.ts",
        ] {
            write(&dir.join(f));
        }
        let concerns = |glob: &str, at: &str, folder: bool| {
            let (place, _) = Place::look(t.path(), glob);
            place.concerns(&dir.join(at), folder)
        };
        for (glob, at, folder, want) in [
            ("**/*.ts", "src/new.ts", false, true),
            ("**/*.ts", "src/app.log", false, false),
            ("**/*.ts", "src/moved", true, true),
            ("**/*.ts", "node_modules/x/i.ts", false, false),
            ("**/*.ts", "env/lib/i.ts", false, true),
            (
                "**/*.ts",
                "env/lib/python3.13/site-packages/i.ts",
                false,
                false,
            ),
            ("node_modules/x/*.ts", "node_modules/x/i.ts", false, true),
            ("src/*.ts", "src/deep/b.ts", false, false),
            ("src/*.ts", "src/deep", true, false),
            ("src/*/*.ts", "src/deep", true, true),
            ("src/*.ts", "src", true, true),
            ("src/*.ts", "other/a.ts", false, false),
            ("later/on/*.ts", "later", true, true),
            ("later/on/*.ts", "Later", true, true),
            ("sp\u{e9}cial/*.ts", "spe\u{301}cial", true, true),
            ("later/on/*.ts", "src/a.ts", false, false),
            ("later/on/*.ts", "app.log", false, false),
            ("package.json", "package.json", false, true),
            ("package.json", "src/a.ts", false, false),
        ] {
            assert_eq!(concerns(glob, at, folder), want, "{glob}: {at}");
        }
    }

    /// A file behind a link is where it is, not where the link is.
    #[cfg(unix)]
    #[test]
    fn what_a_link_leads_to_concerns_it() {
        let t = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(t.path()).unwrap();
        write(&dir.join("shared/one.env"));
        write(&dir.join("shared/two.env"));
        std::fs::create_dir(dir.join("app")).unwrap();
        std::os::unix::fs::symlink(dir.join("shared/one.env"), dir.join("app/.env")).unwrap();
        std::os::unix::fs::symlink(dir.join("shared"), dir.join("app/all")).unwrap();
        let (place, files) = Place::look(&dir.join("app"), ".env");
        assert_eq!(files.len(), 1);
        assert!(place.concerns(&dir.join("shared/one.env"), false));
        assert!(place.concerns(&dir.join("app/.env"), false));
        assert!(!place.concerns(&dir.join("shared/two.env"), false));
        assert!(place.tops.contains(&dir.join("shared")));
        // A folder behind a link that a glob goes through.
        write(&dir.join("shared/sub/three.env"));
        let (place, files) = Place::look(&dir.join("app"), "all/sub/*.env");
        assert_eq!(files.values().filter(|p| !p.folder).count(), 1);
        assert!(place.concerns(&dir.join("shared/sub/new.env"), false));
        assert!(place.concerns(&dir.join("app/all"), false));
    }
}
