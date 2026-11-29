//! State folders named the old way (#186), found and adopted. Until #186 a project's slug hashed the parent of its
//! config path as spelled, so two spellings gave other folders:
//!
//! - (a) `-c <dir>` hashed `<dir>`'s parent (and was named after it);
//! - (b) a folder reached through a symlink (`/tmp` is `/private/tmp` on a Mac) hashed the link, not the real path.
//!
//! When the new folder is missing (or holds only `run/` and a record, which a lock or a failed move leaves), a legacy
//! folder is moved to it only when all of these hold:
//!
//! - it is no project's current folder (a parent folder holding a doze.hcl owns its own slug: `~/work` and
//!   `-c ~/work/api` both had `work-<h>`, and that folder is `~/work`'s);
//! - its record names this very project (sibling folders may have shared one old folder: the record says whose);
//! - nothing runs from it: no daemon answers on its socket, and no pid it recorded (the daemon's, an engine's) is
//!   alive;
//! - its daemon lock and stack lock are free, and are held across the check and the move.
//!
//! Otherwise it is left where it is, and the caller says where.

use crate::paths::{StackKey, absolute, config_root, project_dirs, real, slug_of_root};
use std::fs::File;
use std::path::{Path, PathBuf};

#[path = "legacy_checks.rs"]
mod checks;
pub use checks::live;
use checks::{alive_pid, effectively_missing, holds_hcl, names, try_lock};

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
    /// It is this project's, and a process it recorded (its daemon's, an engine's) is still alive.
    Running(u32),
    /// Its daemon lock or stack lock is held: an older doze is starting or stopping it.
    Busy,
    /// It is the current folder of the project at this path.
    Owned(PathBuf),
    /// Its record names another project (the config path recorded; empty when it has no record).
    Other(String),
    /// It is this project's, but the move failed.
    Move(String),
}

impl Why {
    /// Whether the folder is this project's (a refusal worth saying first).
    fn ours(&self) -> bool {
        matches!(self, Why::Live | Why::Running(_) | Why::Busy | Why::Move(_))
    }
}

impl Legacy {
    /// One line for the person.
    pub fn line(&self) -> String {
        let (key, why) = match self {
            Legacy::Adopted { from, to } => {
                return format!(
                    "moved this project's state from {} to {} (doze now names it by the folder's real path)",
                    from.display(),
                    to.display()
                );
            }
            Legacy::Left { key, why } => (key, why),
        };
        let dir = key.dir().display();
        match why {
            Why::Live => format!(
                "this project's stack runs from its old state folder {dir} (an older doze started it); doze down \
                 stops it there, and the next doze up moves it"
            ),
            Why::Running(pid) => format!(
                "this project's old state folder {dir} is not moved: process {pid} it recorded is still running"
            ),
            Why::Busy => format!(
                "this project's old state folder {dir} is not moved: another doze is starting or stopping it; run \
                 the command again once it is done"
            ),
            Why::Owned(p) => format!(
                "the old state folder {dir} is {}'s own; left where it is",
                p.display()
            ),
            Why::Other(c) if c.is_empty() => {
                format!("an old state folder {dir} has no record of its project; left where it is")
            }
            Why::Other(c) => {
                format!(
                    "an old state folder {dir} belongs to {c}, not this project; left where it is"
                )
            }
            Why::Move(e) => {
                format!("this project's state is still in {dir}: it could not be moved ({e})")
            }
        }
    }
}

/// The legacy slugs of the project at `config` (its folder, or a file in it), the new slug left out, each with the
/// project folder whose current slug it is, when it is one (the parent of `-c <dir>` holding a doze.hcl).
fn candidates(config: &Path) -> Vec<(String, Option<PathBuf>)> {
    let new = crate::slug(config);
    let abs = absolute(config);
    // (b): the folder as spelled, unresolved (the old hash of a doze.hcl's parent).
    let mut out = vec![(slug_of_root(&config_root(config)), None)];
    // (a): `-c <dir>`: the old hash was of the folder's parent, as spelled and through its real path.
    if abs.is_dir()
        && let Some(parent) = abs.parent()
    {
        let owner = holds_hcl(parent).then(|| real(parent));
        out.push((slug_of_root(parent), owner.clone()));
        out.push((slug_of_root(&real(parent)), owner));
    }
    let mut unique: Vec<(String, Option<PathBuf>)> = Vec::new();
    for c in out {
        if c.0 != new && !unique.iter().any(|u| u.0 == c.0) {
            unique.push(c);
        }
    }
    unique
}

/// The legacy slugs of the project at `config`, the new slug left out.
pub fn legacy_slugs(config: &Path) -> Vec<String> {
    candidates(config).into_iter().map(|c| c.0).collect()
}

/// The project folder whose current folder `key` is, from its record: the record's config exists and slugs to it.
fn owned_by_record(key: &StackKey) -> Option<PathBuf> {
    let p = crate::load(key.dir()).ok().flatten()?;
    let config = Path::new(&p.config);
    (!p.config.is_empty() && config.exists() && Some(crate::slug(config)) == Some(key.slug()))
        .then(|| real(&config_root(config)))
}

/// The locks [`adopt`] took on a legacy folder it moved: held by the caller as long as it acts on the stack.
#[derive(Debug, Default)]
pub struct Held(#[allow(dead_code)] Vec<File>);

/// For the project at `config` under `home`: when its state folder is missing, a legacy one is moved there under the
/// rules above. `None`: the new folder is in use, or no legacy folder exists. A second call after an adoption is
/// `None`.
pub fn adopt(home: &Path, config: &Path) -> Option<Legacy> {
    adopt_holding(home, config, false).0
}

/// [`adopt`] for a caller that holds the legacy folder's stack lock itself (`doze update`'s hand-over): that lock is
/// not taken again. The locks taken are returned, held.
pub fn adopt_holding(home: &Path, config: &Path, ctl_held: bool) -> (Option<Legacy>, Held) {
    let new = StackKey::for_config(home, config);
    if !effectively_missing(&new) {
        return (None, Held::default());
    }
    let root = real(&config_root(config));
    let mut left: Option<Legacy> = None;
    for (slug, owner) in candidates(config) {
        let key = StackKey::new(home.join("projects").join(slug));
        if !key.dir().is_dir() {
            continue;
        }
        let (why, held) = judge(&key, owner, &root, ctl_held);
        let Some(why) = why else {
            match move_into(&key, &new) {
                Ok(()) => {
                    let found = Legacy::Adopted {
                        from: key.dir().to_path_buf(),
                        to: new.dir().to_path_buf(),
                    };
                    return (Some(found), Held(held));
                }
                Err(e) => {
                    left = Some(Legacy::Left {
                        key,
                        why: Why::Move(e.to_string()),
                    });
                    continue;
                }
            }
        };
        let better = match &left {
            None => true,
            Some(Legacy::Left { why: w, .. }) => why.ours() && !w.ours(),
            Some(Legacy::Adopted { .. }) => false,
        };
        if better {
            left = Some(Legacy::Left { key, why });
        }
    }
    (left, Held::default())
}

/// Why `key` is not to be moved (`None`: it is), and the locks taken on it while judging.
fn judge(
    key: &StackKey,
    owner: Option<PathBuf>,
    root: &Path,
    ctl_held: bool,
) -> (Option<Why>, Vec<File>) {
    if let Some(o) = owner.or_else(|| owned_by_record(key)) {
        return (Some(Why::Owned(o)), Vec::new());
    }
    if let Err(other) = names(key, root) {
        return (Some(Why::Other(other)), Vec::new());
    }
    if live(key) {
        return (Some(Why::Live), Vec::new());
    }
    let mut held = Vec::new();
    let mut locks = vec![key.run_dir().join("doze.daemon.lock")];
    if !ctl_held {
        locks.push(key.run_dir().join("doze.ctl.lock"));
    }
    for lock in locks {
        match try_lock(&lock) {
            Some(f) => held.push(f),
            None => return (Some(Why::Busy), Vec::new()),
        }
    }
    if let Some(pid) = alive_pid(key) {
        return (Some(Why::Running(pid)), Vec::new());
    }
    (None, held)
}

/// Moves `from` to `to`, clearing what `to` held first (only `run/` and a record: [`effectively_missing`]).
fn move_into(from: &StackKey, to: &StackKey) -> std::io::Result<()> {
    if to.dir().exists() {
        std::fs::remove_dir_all(to.dir())?;
    }
    std::fs::rename(from.dir(), to.dir())
}

/// A legacy folder of the project at `config` that a daemon runs from (looked at only, nothing moved), when its new
/// folder is missing: commands talk to that daemon there, and `down` stops it. Never another project's folder.
pub fn running(home: &Path, config: &Path) -> Option<StackKey> {
    if !effectively_missing(&StackKey::for_config(home, config)) {
        return None;
    }
    let root = real(&config_root(config));
    candidates(config)
        .into_iter()
        .filter(|(_, owner)| owner.is_none())
        .map(|(slug, _)| StackKey::new(home.join("projects").join(slug)))
        .find(|key| {
            key.dir().is_dir()
                && owned_by_record(key).is_none()
                && names(key, &root).is_ok()
                && live(key)
        })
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
/// elsewhere, and which is not the current folder of the parent project it was shared with.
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
            let key = StackKey::new(&dir);
            let parent_owns = candidates(config)
                .iter()
                .any(|(slug, owner)| owner.is_some() && *slug == key.slug());
            (now.dir() != dir && !parent_owns).then(|| Orphan {
                dir,
                config: p.config.clone(),
                now: now.dir().to_path_buf(),
            })
        })
        .collect()
}
