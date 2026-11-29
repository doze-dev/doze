//! State folders named the old way (#186), found and adopted. Until #186 a project's slug hashed the parent of its
//! config path as spelled, so two spellings gave other folders:
//!
//! - (a) `-c <dir>` hashed `<dir>`'s parent (and was named after it);
//! - (b) a folder reached through a symlink (`/tmp` is `/private/tmp` on a Mac) hashed the link, not the real path.
//!
//! When the new folder does not exist yet, a legacy folder is moved to it, but only when its record names this very
//! project (two sibling folders may have shared one old `work-<h>` folder under (a): the record says whose it is) and
//! no daemon answers on its socket (a running stack is not moved under its daemon). Otherwise it is left where it is,
//! and the caller says where.

use crate::paths::{StackKey, absolute, config_root, project_dirs, real, slug_of_root};
use std::path::{Path, PathBuf};

/// What [`adopt`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Legacy {
    /// The legacy folder `from` was moved to `to`, the new one.
    Adopted { from: PathBuf, to: PathBuf },
    /// A legacy folder that may hold this project's state is left at `key`.
    Left { key: StackKey, why: Why },
}

/// Why a legacy folder was not moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// It is this project's, and a daemon answers on its socket: the stack runs from there.
    Live,
    /// Its record names another project (the config path recorded; empty when it has no record).
    Other(String),
    /// It is this project's, but the move failed.
    Move(String),
}

impl Legacy {
    /// One line for the person.
    pub fn line(&self) -> String {
        match self {
            Legacy::Adopted { from, to } => format!(
                "moved this project's state from {} to {} (doze now names it by the folder's real path)",
                from.display(),
                to.display()
            ),
            Legacy::Left { key, why } => match why {
                Why::Live => format!(
                    "this project's stack runs from its old state folder {} (an older doze started it); doze down \
                     stops it there, and the next doze up moves it",
                    key.dir().display()
                ),
                Why::Other(c) if c.is_empty() => format!(
                    "an old state folder {} has no record of its project; left where it is",
                    key.dir().display()
                ),
                Why::Other(c) => format!(
                    "an old state folder {} belongs to {c}, not this project; left where it is",
                    key.dir().display()
                ),
                Why::Move(e) => format!(
                    "this project's state is still in {}: it could not be moved ({e})",
                    key.dir().display()
                ),
            },
        }
    }
}

/// The legacy slugs of the project at `config` (its folder, or a file in it), the new slug left out.
pub fn legacy_slugs(config: &Path) -> Vec<String> {
    let new = crate::slug(config);
    let abs = absolute(config);
    let mut out = Vec::new();
    // (b): the folder as spelled, unresolved (the old hash of a doze.hcl's parent).
    out.push(slug_of_root(&config_root(config)));
    // (a): `-c <dir>`: the old hash was of the folder's parent.
    if abs.is_dir()
        && let Some(parent) = abs.parent()
    {
        out.push(slug_of_root(parent));
        // The parent through its real path too: up from inside the folder spelled it that way.
        out.push(slug_of_root(&real(parent)));
    }
    let mut unique: Vec<String> = Vec::new();
    for s in out {
        if s != new && !unique.contains(&s) {
            unique.push(s);
        }
    }
    unique
}

/// Whether the record in `key` names the project folder `root` (real path): its config is the folder or a file in
/// it. `Err` holds the recorded config (empty without a record).
fn names(key: &StackKey, root: &Path) -> Result<(), String> {
    let Ok(Some(p)) = crate::load(key.dir()) else {
        return Err(String::new());
    };
    let recorded = real(&absolute(Path::new(&p.config)));
    let parent = recorded.parent().map(real);
    if recorded == root || parent.as_deref() == Some(root) {
        Ok(())
    } else {
        Err(p.config)
    }
}

/// Whether a daemon answers on `key`'s control socket.
pub fn live(key: &StackKey) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::net::UnixStream::connect(key.socket()).is_ok()
    }
    #[cfg(not(unix))]
    {
        key.socket().exists() && crate::daemon_pid(key).is_some_and(|p| p.alive)
    }
}

/// For the project at `config` under `home`: when its state folder does not exist, a legacy one ([`legacy_slugs`])
/// is moved there if it is this project's and nothing runs from it. `None`: the new folder exists, or no legacy
/// folder does. A second call after an adoption is `None`.
pub fn adopt(home: &Path, config: &Path) -> Option<Legacy> {
    let new = StackKey::for_config(home, config);
    if new.dir().exists() {
        return None;
    }
    let root = real(&config_root(config));
    let mut left = None;
    for slug in legacy_slugs(config) {
        let key = StackKey::new(home.join("projects").join(slug));
        if !key.dir().is_dir() {
            continue;
        }
        let why = match names(&key, &root) {
            Err(other) => Why::Other(other),
            Ok(()) if live(&key) => Why::Live,
            Ok(()) => match std::fs::rename(key.dir(), new.dir()) {
                Ok(()) => {
                    return Some(Legacy::Adopted {
                        from: key.dir().to_path_buf(),
                        to: new.dir().to_path_buf(),
                    });
                }
                Err(e) => Why::Move(e.to_string()),
            },
        };
        // A folder that is this project's matters more than one that is another's.
        let ours = !matches!(why, Why::Other(_));
        if left.is_none() || ours {
            left = Some(Legacy::Left { key, why });
        }
    }
    left
}

/// A legacy folder of the project at `config` that a daemon runs from (looked at only, nothing moved), when its new
/// folder does not exist: commands talk to that daemon there, and `down` stops it.
pub fn running(home: &Path, config: &Path) -> Option<StackKey> {
    if StackKey::for_config(home, config).dir().exists() {
        return None;
    }
    let root = real(&config_root(config));
    legacy_slugs(config)
        .into_iter()
        .map(|slug| StackKey::new(home.join("projects").join(slug)))
        .find(|key| key.dir().is_dir() && names(key, &root).is_ok() && live(key))
}

/// A state folder whose record names a project that now has another slug: left by an older doze, nothing finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Orphan {
    /// The folder.
    pub dir: PathBuf,
    /// The config its record names.
    pub config: String,
    /// Where that project's state is looked for now.
    pub now: PathBuf,
}

/// The orphaned state folders under `home` (look only): each with a record whose config still exists and slugs
/// elsewhere.
pub fn orphans(home: &Path) -> Vec<Orphan> {
    project_dirs(home)
        .into_iter()
        .filter_map(|dir| {
            let p = crate::load(&dir).ok().flatten()?;
            let config = Path::new(&p.config);
            if p.config.is_empty() || !config.exists() {
                return None;
            }
            let now = StackKey::for_config(home, config);
            (now.dir() != dir).then(|| Orphan {
                dir,
                config: p.config.clone(),
                now: now.dir().to_path_buf(),
            })
        })
        .collect()
}
