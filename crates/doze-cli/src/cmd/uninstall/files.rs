//! The doze home's own files: which can be made again and go, which are data and stay unless they are asked for, and which
//! a part that is still on the machine needs. A file doze does not know is taken for data.

use std::io;
use std::path::{Path, PathBuf};

/// Made again when they are needed, or of no use without doze.
const MADE: [&str; 9] = [
    "modules",
    "downloads",
    "registry",
    "cache",
    "desk",
    "reports",
    "bin",
    "locks",
    "update.json",
];
/// What the names' set-up, the domains' routes and the certificate authority go by.
const NAMES: [&str; 15] = [
    "ca",
    "names.json",
    "names.json.lock",
    "names.ports.json",
    "names.ports.json.lock",
    "names-users",
    "routes.json",
    "routes.json.lock",
    "domains.json",
    "loopback.json",
    "aws-ingress.json",
    "netd.pid",
    "netd.resolver",
    "fixed.json",
    "homes",
];
/// The projects' data, and what doze keeps to look after it: it says nothing on its own.
const PROJECTS: &str = "projects";
const WITH_PROJECTS: [&str; 3] = ["shared", "resets", "held"];
/// The container engine's folder, and its data in it.
const ENGINE: &str = "containers";
const ENGINE_DATA: &str = "data";

/// Parts still on the machine, or somebody else's, whose files stay.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Keep {
    pub(crate) names: bool,
    pub(crate) engine: bool,
}

/// What is in the home.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Files {
    /// Goes with doze.
    pub(crate) made: Vec<PathBuf>,
    /// Somebody's data: the projects', the engine's, and what doze does not know.
    pub(crate) projects: Option<PathBuf>,
    pub(crate) engine: Option<PathBuf>,
    pub(crate) unknown: Vec<PathBuf>,
    /// Goes with the projects' data.
    with_projects: Vec<PathBuf>,
}

fn names_in(dir: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    all.sort();
    all
}

fn has_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some())
}

impl Files {
    /// Sorts what is in `home`; what `keep` says is needed is left out of it.
    pub(crate) fn look(home: &Path, keep: Keep) -> Files {
        let mut f = Files::default();
        for at in names_in(home) {
            let name = at.file_name().unwrap_or_default().to_string_lossy();
            let name = name.as_ref();
            if NAMES.contains(&name) {
                if !keep.names {
                    f.made.push(at);
                }
            } else if name == ENGINE {
                if !keep.engine {
                    f.engine_folder(&at);
                }
            } else if name == PROJECTS && has_files(&at) {
                f.projects = Some(at);
            } else if WITH_PROJECTS.contains(&name) {
                f.with_projects.push(at);
            } else if name == PROJECTS || MADE.contains(&name) {
                f.made.push(at);
            } else {
                f.unknown.push(at);
            }
        }
        if f.projects.is_none() {
            f.made.append(&mut f.with_projects);
        }
        f
    }

    fn engine_folder(&mut self, at: &Path) {
        let data = at.join(ENGINE_DATA);
        if has_files(&data) {
            let rest = names_in(at).into_iter().filter(|p| *p != data);
            self.made.extend(rest);
            self.engine = Some(data);
        } else {
            self.made.push(at.to_path_buf());
        }
    }

    /// Whether none of it is somebody's data.
    pub(crate) fn no_data(&self) -> bool {
        self.projects.is_none() && self.engine.is_none() && self.unknown.is_empty()
    }

    /// Everything that is data and goes when it is asked for. What doze does not know goes only from the home that is
    /// doze's own by its name (`whole`): a `DOZE_HOME` may be a folder with other things in it.
    pub(crate) fn data(&self, whole: bool) -> Vec<&PathBuf> {
        let unknown = self.unknown.iter().filter(|_| whole);
        self.projects
            .iter()
            .chain(&self.with_projects)
            .chain(&self.engine)
            .chain(unknown)
            .collect()
    }
}

/// Removes each of `paths`, a link as a link; the ones that could not be, and why. A path that is gone is gone.
pub(crate) fn remove<'a>(
    paths: impl IntoIterator<Item = &'a PathBuf>,
) -> Vec<(PathBuf, io::Error)> {
    paths
        .into_iter()
        .filter_map(|p| match remove_one(p) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Some((p.clone(), e)),
            _ => None,
        })
        .collect()
}

fn remove_one(p: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(p)?.is_dir() {
        std::fs::remove_dir_all(p)
    } else {
        std::fs::remove_file(p)
    }
}

/// Removes the folders that are left empty: the engine's, then the home itself.
pub(crate) fn remove_empty(home: &Path) {
    let _ = std::fs::remove_dir(home.join(ENGINE));
    let _ = std::fs::remove_dir(home);
}

/// What `path` takes on the disk, links not followed. A database file's holes and an engine's sparse disk count for what
/// they take, not for their length.
pub(crate) fn size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    let mut total = on_disk(&meta);
    let mut dirs = if meta.is_dir() {
        vec![path.to_path_buf()]
    } else {
        Vec::new()
    };
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if let Ok(m) = e.metadata() {
                total = total.saturating_add(on_disk(&m));
                if m.is_dir() {
                    dirs.push(e.path());
                }
            }
        }
    }
    total
}

#[cfg(unix)]
fn on_disk(m: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt as _;
    m.blocks().saturating_mul(512)
}

#[cfg(not(unix))]
fn on_disk(m: &std::fs::Metadata) -> u64 {
    m.len()
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
