//! State folders named the old way (#186), found and adopted. Until #186 a project's slug hashed the parent of its
//! config path as spelled, so two spellings gave other folders:
//!
//! - (a) `-c <dir>` hashed `<dir>`'s parent (and was named after it);
//! - (b) a folder reached through a symlink (`/tmp` is `/private/tmp` on a Mac) hashed the link, not the real path.
//!
//! A folder is found by those names alone. One whose record names this project's folder and that has another name is not
//! moved, and nothing in it is stopped: the record's path may have led to another folder when it was written. Nor is one
//! whose record may be of another folder all the same: a link stands in that one's place now (`checks::certain`, the one
//! place that says so). A person is asked about both ([`crate::moved`]).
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

use crate::moves::{self, Held};
use crate::paths::{StackKey, absolute, config_root, project_dirs, real, slug_of_root};
use doze_order::Order;
use doze_os::fs::{Lock, rename_folder};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[path = "legacy_checks.rs"]
mod checks;
pub(crate) use checks::certain;
pub use checks::live;
use checks::{
    NewState, alive_pid, holds_doze_hcl, names, new_state, ours, stamp, try_lock, uncertain,
};

/// What [`adopt`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Legacy {
    /// The legacy folder `from` was moved to `to`, the new one; what `to` held before (only `run/` and a record) was
    /// set aside to `aside`, never deleted.
    Adopted {
        from: PathBuf,
        to: PathBuf,
        aside: Option<PathBuf>,
    },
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
    /// The NEW folder (`key`) holds only `run/`, and its daemon lock or stack lock is held: a daemon is starting in it.
    Starting,
    /// It is the current folder of the project at this path.
    Owned(PathBuf),
    /// Its record names another project (the config path recorded; empty when it has no record).
    Other(String),
    /// It is this project's, and another doze had the lock for moving folders all the while ([`crate::moves::alone`]).
    Moving,
    /// It is this project's, but the move failed.
    Move(String),
}

impl Why {
    /// Whether the folder is this project's: the stack is held there (a refusal worth saying first, and one a
    /// hand-over stops for).
    pub fn ours(&self) -> bool {
        matches!(
            self,
            Why::Live | Why::Running(_) | Why::Busy | Why::Starting | Why::Moving | Why::Move(_)
        )
    }
}

impl Legacy {
    /// One line for the person.
    pub fn line(&self) -> String {
        let (key, why) = match self {
            Legacy::Adopted { from, to, aside } => {
                let kept = aside.as_ref().map_or_else(String::new, |a| {
                    format!("; what {} held is kept in {}", to.display(), a.display())
                });
                return format!(
                    "moved this project's state from {} to {} (doze now names it by the folder's real path){kept}",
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
            Why::Starting => format!(
                "this project's state folder {dir} is in use (a doze is starting the stack there); nothing was \
                 moved into it; run the command again once it is done"
            ),
            Why::Moving => format!(
                "this project's old state folder {dir} is not moved: another doze is moving state folders now; run the \
                 command again once it is done"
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
        let owner = holds_doze_hcl(parent).then(|| real(parent));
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

/// Whether the state folder `key`, that the project at `config` runs from, may be another folder's by its record, and holds
/// something that a start elsewhere would be without.
pub fn may_be_anothers(key: &StackKey, config: &Path) -> bool {
    uncertain(key, &real(&config_root(config))) && !crate::moved::held_in(key.dir()).is_empty()
}

/// Whether the project of the record `p` is still where it says: its path gives the name of its state folder.
pub(crate) fn still_there(p: &crate::Project) -> bool {
    let key = StackKey::new(p.dir());
    let config = Path::new(&p.config);
    let root = config_root(config);
    crate::slug(config) == key.slug() || (real(&root) == root && named_after(&key, &root))
}

/// Whether an older doze named the state folder `key` after the project folder `root` as that is spelled.
pub(crate) fn named_after(key: &StackKey, root: &Path) -> bool {
    let slug = key.slug();
    let parent = root.parent();
    slug_of_root(root) == slug
        || parent.is_some_and(|p| slug_of_root(p) == slug || slug_of_root(&real(p)) == slug)
}

/// The project folder whose current folder `key` is, from its record: what it starts with exists and slugs to it. That may
/// be a folder without a doze.hcl, with other files that `-c` of the folder reads.
pub(crate) fn owned_by_record(key: &StackKey) -> Option<PathBuf> {
    let config = &crate::load(key.dir()).ok().flatten()?.starts_with();
    (config.is_absolute() && config.exists() && Some(crate::slug(config)) == Some(key.slug()))
        .then(|| real(&config_root(config)))
}

/// How [`adopt_with`] is called.
#[derive(Debug, Clone, Copy, Default)]
pub struct Opts {
    /// The caller holds the legacy folder's stack lock (`doze update`'s hand-over): not taken again.
    pub legacy_ctl_held: bool,
    /// The caller holds the new folder's stack lock (`up`, `run`, `down`): not taken again.
    pub new_ctl_held: bool,
    /// Adopt only when the new folder does not exist at all (the daemon: a CLI starting it holds files in `run/`).
    pub only_if_absent: bool,
}

/// For the project at `config` under `home`: when its state folder is missing, a legacy one is moved there under the
/// rules above. `None`: the new folder is in use, or no legacy folder exists. A second call after an adoption is
/// `None`.
pub fn adopt(home: &Path, config: &Path) -> Option<Legacy> {
    adopt_with(home, config, Opts::default(), Held::default()).0
}

/// [`adopt`] as `opts` says; `given`: the locks that the caller holds. All that are held after it are returned.
///
/// A new folder holding only `run/` is taken only with its daemon lock and stack lock free (a daemon starting there
/// holds the first from the start, long before it writes its pid), and that folder is set aside as
/// `<slug>.replaced-<UTC time>`, never deleted. What keeps others away during the move is said in [`crate::moves`].
pub fn adopt_with(home: &Path, config: &Path, opts: Opts, given: Held) -> (Option<Legacy>, Held) {
    let new = StackKey::for_config(home, config);
    let root = real(&config_root(config));
    let old: Vec<(StackKey, Option<PathBuf>)> = candidates(config)
        .into_iter()
        .map(|(slug, owner)| (StackKey::new(home.join("projects").join(slug)), owner))
        // Not where a person said to start without it, or says whose it is.
        .filter(|(key, _)| {
            key.dir().is_dir()
                && !crate::moved::left(new.dir(), key.dir())
                && !uncertain(key, &root)
        })
        .collect();
    if old.is_empty() || new_state(&new) == NewState::InUse {
        return (None, given);
    }
    // All that is looked at from here on is looked at under it.
    let _alone = match moves::alone(home) {
        Ok(lock) => lock,
        Err(e) => {
            let why = match e.kind() {
                std::io::ErrorKind::WouldBlock => Why::Moving,
                _ => Why::Move(e.to_string()),
            };
            let left = standing(home, config).map(|key| Legacy::Left { key, why });
            return (left, given);
        }
    };
    // Its data is on its way (`crate::half_way`), and this is not where it goes.
    if !matches!(crate::half_way::Plan::of(new.dir()), Ok(None)) {
        return (None, given);
    }
    let ours = standing(home, config).is_some();
    match hold_new(&new, opts, ours) {
        Ok(Some(locks)) => adopt_one(&new, (locks, given), &old, (&root, opts.legacy_ctl_held)),
        Ok(None) => (None, given),
        Err(why) => (Some(Legacy::Left { key: new, why }), given),
    }
}

/// The locks of the new folder, as far as it has any; `None`: nothing is to be moved there. `ours`: there is something of this
/// project's to move.
fn hold_new(new: &StackKey, opts: Opts, ours: bool) -> Result<Option<Vec<Lock>>, Why> {
    match new_state(new) {
        NewState::Absent => return Ok(Some(Vec::new())),
        NewState::InUse => return Ok(None),
        NewState::OnlyRun if opts.only_if_absent => return Ok(None),
        NewState::OnlyRun => {}
    }
    let mut locks = vec![new.run_dir().join("doze.daemon.lock")];
    if !opts.new_ctl_held {
        locks.push(new.run_dir().join("doze.ctl.lock"));
    }
    // Nothing of this project's to move: whoever starts there is in nobody's way.
    if !ours && locks.iter().any(|l| try_lock(l).is_none()) {
        return Ok(None);
    }
    patiently(|| all_of(&locks).ok_or(Why::Starting)).map(Some)
}

/// Moves the first of `old` that may be moved to `new`, whose locks these are, with what the caller gave.
fn adopt_one(
    new: &StackKey,
    (locks, mut held): (Vec<Lock>, Held),
    old: &[(StackKey, Option<PathBuf>)],
    (root, ctl_held): (&Path, bool),
) -> (Option<Legacy>, Held) {
    let mut left: Option<Why> = None;
    let mut at = None;
    for (key, owner) in old {
        let (why, its) = judge(key, owner.clone(), root, ctl_held);
        let Some(why) = why else {
            held.add(locks);
            held.add(its);
            held.before_rename();
            let (from, to) = (key.dir().to_path_buf(), new.dir().to_path_buf());
            let found = match move_into(key, new) {
                Ok(aside) => Legacy::Adopted { from, to, aside },
                Err(e) => Legacy::Left {
                    key: key.clone(),
                    why: Why::Move(e.to_string()),
                },
            };
            return (Some(found), held);
        };
        if left.as_ref().is_none_or(|w| why.ours() && !w.ours()) {
            (left, at) = (Some(why), Some(key.clone()));
        }
    }
    let left = at.zip(left).map(|(key, why)| Legacy::Left { key, why });
    (left, held)
}

/// The old folder of the project at `config` that is this project's, whatever stands in the way of moving it.
fn standing(home: &Path, config: &Path) -> Option<StackKey> {
    let root = real(&config_root(config));
    candidates(config)
        .into_iter()
        .map(|(slug, owner)| (StackKey::new(home.join("projects").join(slug)), owner))
        .find(|(key, owner)| {
            key.dir().is_dir()
                && owner.is_none()
                && owned_by_record(key).is_none()
                && ours(key, &root)
        })
        .map(|(key, _)| key)
}

/// The old folder that the project at `config` would start beside, without what is in it: it is this project's, the new one
/// holds nothing, and nobody said to start so ([`crate::moved::left`]). One with nothing of any block is none. Looked at only.
pub fn beside(home: &Path, config: &Path) -> Option<StackKey> {
    let new = StackKey::for_config(home, config);
    if new_state(&new) == NewState::InUse
        || !matches!(crate::half_way::Plan::of(new.dir()), Ok(None))
    {
        return None;
    }
    standing(home, config)
        .filter(|old| !crate::moved::left(new.dir(), old.dir()))
        .filter(|old| !crate::moved::held_in(old.dir()).is_empty())
}

/// What is said of one that [`beside`] found.
pub fn beside_line(old: &StackKey) -> String {
    format!(
        "what doze keeps of this project is still in its old state folder {}",
        old.dir().display()
    )
}

/// Why `key` is not to be moved (`None`: it is), and the locks taken on it while judging.
fn judge(
    key: &StackKey,
    owner: Option<PathBuf>,
    root: &Path,
    ctl_held: bool,
) -> (Option<Why>, Vec<Lock>) {
    if let Some(o) = owner.or_else(|| owned_by_record(key)) {
        return (Some(Why::Owned(o)), Vec::new());
    }
    if let Err(other) = names(key, root) {
        return (Some(Why::Other(other)), Vec::new());
    }
    match patiently(|| idle(key, ctl_held)) {
        Ok(held) => (None, held),
        Err(why) => (Some(why), Vec::new()),
    }
}

/// How long a lock is waited for, and how long between two tries.
const WAIT: Duration = Duration::from_secs(3);
const BETWEEN: Duration = Duration::from_millis(10);

/// What `locks` takes. A lock that is held is waited for a few seconds: who only looks whether a daemon has it (the app does,
/// every so often) has it shared for that instant.
fn patiently<T>(locks: impl Fn() -> Result<T, Why>) -> Result<T, Why> {
    let until = Instant::now() + WAIT;
    loop {
        match locks() {
            Err(Why::Busy | Why::Starting) if Instant::now() < until => {
                std::thread::sleep(BETWEEN);
            }
            done => return done,
        }
    }
}

/// Every one of `locks`, or none.
fn all_of(locks: &[PathBuf]) -> Option<Vec<Lock>> {
    locks.iter().map(|l| try_lock(l)).collect()
}

/// The locks of `key`, from which nothing runs; `ctl_held`: the caller holds its stack lock.
pub(crate) fn hold(key: &StackKey, ctl_held: bool) -> Result<Vec<Lock>, Legacy> {
    let left = |why| Legacy::Left {
        key: key.clone(),
        why,
    };
    patiently(|| idle(key, ctl_held)).map_err(left)
}

/// It holds only `run/` and a record.
pub(crate) fn only_run(key: &StackKey) -> bool {
    new_state(key) == NewState::OnlyRun
}

/// Nothing is in the way in the state folder `dir`: it is not there, or a command that looked, and started nothing, made it.
#[must_use]
pub fn is_free(dir: &Path) -> bool {
    let key = StackKey::new(dir);
    !dir.exists() || only_run(&key) && !live(&key)
}

/// It holds only `run/`: nothing ran there yet.
pub(crate) fn is_bare(key: &StackKey) -> bool {
    only_run(key) && !key.record().exists()
}

/// The name that `dir` gets when it is set aside now, next to it: `<slug>.replaced-<UTC time>`.
pub(crate) fn free_aside(dir: &Path) -> PathBuf {
    let slug = StackKey::new(dir).slug();
    let mut when = std::time::SystemTime::now();
    loop {
        let aside = dir.with_file_name(format!("{slug}{}{}", crate::paths::SET_ASIDE, stamp(when)));
        if !aside.exists() {
            return aside;
        }
        when += std::time::Duration::from_secs(1);
    }
}

/// The locks of `key`, from which nothing runs.
fn idle(key: &StackKey, ctl_held: bool) -> Result<Vec<Lock>, Why> {
    if live(key) {
        return Err(Why::Live);
    }
    let mut locks = vec![key.run_dir().join("doze.daemon.lock")];
    if !ctl_held {
        locks.push(key.run_dir().join("doze.ctl.lock"));
    }
    let held = all_of(&locks).ok_or(Why::Busy)?;
    match alive_pid(key) {
        Some(pid) => Err(Why::Running(pid)),
        None => Ok(held),
    }
}

/// Moves `from` to `to`. What `to` held (only `run/` and a record: [`NewState::OnlyRun`]) is set aside first as
/// `<slug>.replaced-<UTC time>`, and put back if the move fails: nothing is deleted. Where it was set aside.
fn move_into(from: &StackKey, to: &StackKey) -> std::io::Result<Option<PathBuf>> {
    let aside = if to.dir().exists() {
        let aside = free_aside(to.dir());
        rename_folder(to.dir(), &aside)?;
        // Its locks were let go of for that, and somebody may have been there and gone since.
        if !doze_os::fs::moves_open() && !only_run(&StackKey::new(&aside)) {
            let e = std::io::Error::other("another doze was at work in it");
            return Err(put_back(&aside, to.dir(), e));
        }
        Some(aside)
    } else {
        None
    };
    if let Err(e) = rename_folder(from.dir(), to.dir()) {
        return Err(match &aside {
            Some(aside) => put_back(aside, to.dir(), e),
            None => e,
        });
    }
    Ok(aside)
}

/// The folder set aside at `aside` gets its name `dir` again, as `e` stopped the move. What to say: `e`, and where the
/// folder is if it could not.
fn put_back(aside: &Path, dir: &Path, e: std::io::Error) -> std::io::Error {
    let Err(back) = rename_folder(aside, dir) else {
        return e;
    };
    let (kind, dir, aside) = (e.kind(), dir.display(), aside.display());
    let why =
        format!("{e}; and putting {aside} back at {dir} failed ({back}): it is still at {aside}");
    std::io::Error::new(kind, why)
}

/// A legacy folder of the project at `config` that a daemon runs from (looked at only, nothing moved), when its new
/// folder is missing: commands talk to that daemon there, and `down` stops it. Never another project's folder.
pub fn running(home: &Path, config: &Path) -> Option<StackKey> {
    let new = StackKey::for_config(home, config);
    if new_state(&new) == NewState::InUse {
        return None;
    }
    let root = real(&config_root(config));
    candidates(config)
        .into_iter()
        .filter(|(_, owner)| owner.is_none())
        .map(|(slug, _)| StackKey::new(home.join("projects").join(slug)))
        .find(|key| {
            key.dir().is_dir()
                && !crate::moved::left(new.dir(), key.dir())
                && owned_by_record(key).is_none()
                && ours(key, &root)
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
    /// The parent project whose folder this is taken to be (its `doze.hcl` is there), so adoption leaves it alone:
    /// said, so a child's state in it is not stranded silently.
    pub owner: Option<PathBuf>,
}

/// The orphaned state folders under `home` (look only): each with a record whose config still exists and slugs
/// elsewhere. One taken to be a parent project's own folder is listed with that owner.
pub fn orphans(home: &Path) -> Vec<Orphan> {
    project_dirs(home)
        .into_iter()
        .filter_map(|dir| {
            let p = crate::load(&dir).ok().flatten()?;
            let config = Path::new(&p.config);
            if !config.is_absolute() || !config.exists() {
                return None;
            }
            let now = StackKey::for_config(home, config);
            let key = StackKey::new(&dir);
            let owner = candidates(config)
                .into_iter()
                .find(|(slug, owner)| owner.is_some() && *slug == key.slug())
                .and_then(|(_, owner)| owner);
            (now.dir() != dir).then(|| Orphan {
                dir,
                config: p.config.clone(),
                now: now.dir().to_path_buf(),
                owner,
            })
        })
        .collect()
}

/// A folder adoption set aside instead of deleting it (what a new folder held before a legacy one was moved there).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetAside {
    /// The folder.
    pub dir: PathBuf,
    /// When, as its name says (`YYYYMMDDTHHMMSSZ`, UTC).
    pub when: String,
}

/// What speaks against deleting the folder `dir`, which was set aside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    /// Data was on its way when doze was stopped, and this may be the only copy.
    HalfWay(Box<crate::half_way::Plan>),
    /// `doze up --give-data-back` puts it back, for the project in this folder.
    ToGiveBack(PathBuf),
    /// It holds something of these blocks.
    Holds(Vec<String>),
}

/// Why the folder `dir`, set aside under `home`, is not to be deleted; `None`: nothing is known.
pub fn wanted(home: &Path, dir: &Path) -> Option<Wanted> {
    let on_its_way = crate::half_way::all(home);
    if let Some(plan) = on_its_way.into_iter().find(|p| p.names(dir)) {
        return Some(Wanted::HalfWay(Box::new(plan)));
    }
    let keeps = |p: &crate::Project| {
        crate::moved::taken(p.dir()).is_some_and(|t| t.aside.as_deref() == Some(dir))
    };
    if let Some(p) = crate::list(home).into_iter().find(keeps) {
        return Some(Wanted::ToGiveBack(config_root(Path::new(&p.config))));
    }
    let blocks = crate::moved::held_in(dir);
    (!blocks.is_empty()).then_some(Wanted::Holds(blocks))
}

/// The folders set aside under `home` (look only), in name order.
pub fn set_aside(home: &Path) -> Vec<SetAside> {
    let Ok(entries) = std::fs::read_dir(home.join("projects")) else {
        return Vec::new();
    };
    let mut out: Vec<SetAside> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let (_, when) = name.split_once(crate::paths::SET_ASIDE)?;
            Some(SetAside {
                dir: e.path(),
                when: when.to_owned(),
            })
        })
        .collect();
    out.order_by(|a, b| a.dir.cmp(&b.dir));
    out
}
