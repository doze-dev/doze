//! Where a stack's state lives, as the Go doze lays it out: `<home>/projects/<slug>/`, its runtime files in `run/`.
//! A stack is keyed by that folder, as the Go app keys it.

use doze_order::Order;
use sha2::{Digest, Sha256};
use std::path::{Component, Path, PathBuf};

/// A stack's key: its state folder, `<home>/projects/<slug>`. The Go app keys stacks the same way, so a key names one
/// stack whether it is running (found by its socket) or stopped (found by its record).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StackKey(PathBuf);

impl StackKey {
    /// The key of the state folder `dir`.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self(dir.into())
    }

    /// The key of the stack whose control socket is `sock` (`<key>/run/doze.admin.sock`).
    pub fn from_socket(sock: &Path) -> Option<Self> {
        sock.parent()?.parent().map(Self::new)
    }

    /// The key of the stack whose doze.hcl is at `config`, under `home`.
    pub fn for_config(home: &Path, config: &Path) -> Self {
        Self(home.join("projects").join(slug(config)))
    }

    /// The state folder.
    pub fn dir(&self) -> &Path {
        &self.0
    }

    /// The folder's slug: `<base>-<hash>`.
    pub fn slug(&self) -> String {
        self.0
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// Whether this is the state folder of the project in `folder`: as spelled, or by its real path. One that was set aside
    /// or is being deleted is that of the project it was.
    #[must_use]
    pub fn is_for(&self, folder: &Path) -> bool {
        let its = self.slug();
        let its = its.split('.').next().unwrap_or_default();
        its == slug_of_root(folder) || its == slug(&folder.join("doze.hcl"))
    }

    /// The name of the project's folder, as far as the slug has it; empty for a folder with another name than a slug.
    #[must_use]
    pub fn project_name(&self) -> String {
        let its = self.slug();
        let its = its.split('.').next().unwrap_or_default();
        let is_hash = |h: &str| h.len() == 8 && h.bytes().all(|b| b.is_ascii_hexdigit());
        match its.rsplit_once('-') {
            Some((name, hash)) if is_hash(hash) => name.to_owned(),
            _ => String::new(),
        }
    }

    /// The runtime folder: sockets, pid file, log, journal.
    pub fn run_dir(&self) -> PathBuf {
        self.0.join("run")
    }

    /// The daemon's control socket.
    pub fn socket(&self) -> PathBuf {
        self.run_dir().join("doze.admin.sock")
    }

    /// The daemon's pid file.
    pub fn pid_file(&self) -> PathBuf {
        self.run_dir().join("doze.pid")
    }

    /// The daemon's log.
    pub fn log_file(&self) -> PathBuf {
        self.run_dir().join("doze.log")
    }

    /// The daemon's journal (read with doze-journal).
    pub fn journal(&self) -> PathBuf {
        self.run_dir().join("journal.jsonl")
    }

    /// The project record.
    pub fn record(&self) -> PathBuf {
        self.0.join(crate::FILE_NAME)
    }
}

/// The slug of the project whose doze.hcl is at `config`: the base name of its folder, lowercased with every run of
/// other characters made one dash, then a dash and the first 8 hex digits of the SHA-256 of the folder's path. So two
/// projects with one base name never share a folder.
///
/// `config` may be the folder itself (`-c <dir>`). The folder's real path is hashed (symlinks resolved, on Unix), so
/// every spelling of one project is one slug (#186; `doze_config::paths::project_slug` agrees). Go hashed the
/// parent of the path as given, lexically: [`crate::legacy`] finds and adopts a folder named that way.
pub fn slug(config: &Path) -> String {
    if config.as_os_str().is_empty() {
        return "default".to_owned();
    }
    slug_of_root(&real(&config_root(config)))
}

/// The folder a config path names: the path itself when it is a folder, else its parent (absolute, lexical).
pub(crate) fn config_root(config: &Path) -> PathBuf {
    let abs = absolute(config);
    if abs.is_dir() {
        abs
    } else {
        abs.parent().map_or_else(|| abs.clone(), Path::to_path_buf)
    }
}

/// `dir`'s real path on Unix (as given when it cannot be resolved). Windows keeps the lexical path: its canonical
/// paths are verbatim (`\\?\C:\…`), which would move every slug there.
pub(crate) fn real(dir: &Path) -> PathBuf {
    if cfg!(unix) {
        std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
    } else {
        dir.to_path_buf()
    }
}

/// The slug of the state folder for the project folder `root`, hashed as spelled.
pub(crate) fn slug_of_root(root: &Path) -> String {
    let hash = hex::encode(Sha256::digest(root.to_string_lossy().as_bytes()));
    let base = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!("{}-{}", sanitize(&base), hash.get(..8).unwrap_or(&hash))
}

/// Go's `filepath.Abs`: joined to the working directory if relative, then cleaned lexically (no symlinks resolved).
pub(crate) fn absolute(path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn sanitize(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in s.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            out.push(ch);
            dash = false;
        } else if !dash {
            out.push('-');
            dash = true;
        }
    }
    let out = out.trim_matches('-');
    if out.is_empty() { "project" } else { out }.to_owned()
}

/// The mark in the name of a folder adoption set aside (`<slug>.replaced-<UTC time>`, [`crate::legacy`]).
pub(crate) const SET_ASIDE: &str = ".replaced-";

/// Every folder under `<home>/projects`, in name order (Go's glob order). None when there is no such folder. A
/// folder set aside by adoption ([`SET_ASIDE`]) is no project: listed only by [`crate::legacy::set_aside`]. Nor is one
/// whose deletion was cut short ([`crate::deleted`]).
pub(crate) fn project_dirs(home: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(home.join("projects")) else {
        return Vec::new();
    };
    let mut names: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.file_name()))
        .filter(|n| !n.to_string_lossy().contains(SET_ASIDE))
        .filter(|n| !crate::deleted::is_remnant(Path::new(n)))
        .collect();
    names.order();
    names
        .into_iter()
        .map(|n| home.join("projects").join(n))
        .collect()
}
