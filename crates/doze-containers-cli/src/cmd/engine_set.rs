//! The engine's sets on a Mac (doze-containers' `docs/port/containers/PACKAGING.md`, sections 4, 10 and 11): the set
//! a front door carries (beside `dzc` or `doze`, or inside Doze.app), the versioned copies under
//! `<home>/containers/engine/` the launchd job runs, and which of two sets provides the engine.
//!
//! The rule (one engine per machine): the newer set provides it. A front door installs its own set only when it is
//! newer than the copy in use; the same version is never installed twice, nothing is replaced by an older one, and
//! a developer's set (built from a tree with uncommitted changes) never goes over a released one. The copy in use
//! and the one before it are kept: going back one step is pointing the job at the one before.

use doze_containers_client::launchd::{DAEMON, DAEMON_BEFORE};
use doze_order::Order;
use doze_os::fs::Whose;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A set's record of itself.
pub(crate) const MANIFEST: &str = "manifest.json";
/// What the installs keep about the copies, beside them.
const STATE: &str = "state.json";
/// The most a manifest may be.
const MANIFEST_LIMIT: u64 = 1 << 20;

/// Where the copies are: `<home>/containers/engine`.
pub(crate) fn engines(home: &Path) -> PathBuf {
    home.join("containers").join("engine")
}

/// A set's `manifest.json`: what `cargo xtask containers-assets` wrote (the fields an installer reads).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Manifest {
    /// The engine's version.
    pub engine: String,
    /// The commit it was built from.
    pub commit: String,
    /// Built from a tree with uncommitted changes: a developer's set.
    #[serde(default)]
    pub dirty: bool,
    /// Every file of the set (the manifest aside), by name.
    pub files: BTreeMap<String, Entry>,
}

/// One file of a set.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Entry {
    pub bytes: u64,
    pub sha256: String,
}

/// A set on disk: where, its manifest, and the manifest's bytes (two sets are the same set when these are).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Set {
    pub dir: PathBuf,
    pub manifest: Manifest,
    pub raw: Vec<u8>,
}

impl Set {
    /// The set in `dir`, by its manifest. The files themselves are checked when the set is copied.
    pub(crate) fn read(dir: &Path) -> Result<Set, String> {
        let path = dir.join(MANIFEST);
        let size = std::fs::metadata(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .len();
        if size > MANIFEST_LIMIT {
            return Err(format!(
                "{} is {size} bytes: not a manifest",
                path.display()
            ));
        }
        let raw = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let manifest: Manifest =
            serde_json::from_slice(&raw).map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(bad) = manifest.files.keys().find(|n| !plain_name(n)) {
            return Err(format!(
                "{} names {bad:?}, which is not a file name",
                path.display()
            ));
        }
        Ok(Set {
            dir: dir.to_path_buf(),
            manifest,
            raw,
        })
    }

    /// Its copy's name: `<engine>-<commit, 12 hex>[-dirty]`, the name `containers-assets` gives a set.
    pub(crate) fn name(&self) -> String {
        let m = &self.manifest;
        let commit: String = m.commit.chars().take(12).collect();
        let dirty = if m.dirty { "-dirty" } else { "" };
        format!("{}-{commit}{dirty}", m.engine)
    }

    /// What it is, in a few words: `0.3.0 (abcdef012345)`, `0.3.0 (a developer's build)`.
    pub(crate) fn said(&self) -> String {
        let commit: String = self.manifest.commit.chars().take(12).collect();
        if self.manifest.dirty {
            format!("{} (a developer's build of {commit})", self.manifest.engine)
        } else {
            format!("{} ({commit})", self.manifest.engine)
        }
    }
}

/// Whether `dir` is a set, with no other file in it than the ones its manifest names.
pub(crate) fn is_set(dir: &Path) -> bool {
    let Ok(set) = Set::read(dir) else {
        return false;
    };
    std::fs::read_dir(dir).is_ok_and(|mut all| {
        all.all(|e| {
            e.is_ok_and(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                name == MANIFEST || set.manifest.files.contains_key(&name)
            })
        })
    })
}

/// What every engine's copy has, whatever its manifest says or whether it still has one.
const PROGRAMS: [&str; 6] = [
    DAEMON,
    DAEMON_BEFORE,
    "doze-vmm",
    "Image",
    "initramfs.cpio",
    MANIFEST,
];

/// Whose `at` is, which is the folder of the copies `engines` or in it: the installs' record, and in each copy the files its
/// manifest names. Anything else somebody put there.
pub(crate) fn whose(engines: &Path, at: &Path) -> Whose {
    let Ok(rel) = at.strip_prefix(engines) else {
        return Whose::Theirs;
    };
    let rel: Vec<String> = rel
        .iter()
        .map(|part| part.to_string_lossy().into_owned())
        .collect();
    let rel: Vec<&str> = rel.iter().map(String::as_str).collect();
    // `<version>-<commit>`, or `.<version>-<commit>.partial`.
    let is_copy = |name: &str| {
        let name = name.trim_start_matches('.');
        name.starts_with(|c: char| c.is_ascii_digit()) && name.contains('-')
    };
    let doze = match rel.as_slice() {
        [] => return Whose::Folder,
        [name] if is_copy(name) && at.is_dir() => return Whose::Folder,
        [STATE | ".state.json.new"] => std::fs::read(at)
            .is_ok_and(|text| text.is_empty() || serde_json::from_slice::<State>(&text).is_ok()),
        [".install.lock"] => std::fs::metadata(at).is_ok_and(|m| m.len() == 0),
        [copy, file] if is_copy(copy) => {
            PROGRAMS.contains(file)
                || Set::read(&engines.join(copy))
                    .is_ok_and(|s| s.manifest.files.contains_key(*file))
        }
        _ => false,
    };
    if doze { Whose::Doze } else { Whose::Theirs }
}

/// A name with no directory in it, so a manifest cannot name a file outside its set.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name != MANIFEST
        && !name.contains('/')
        && !name.contains('\0')
}

/// What a front door does with its own set, given the copy in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Adopt {
    /// No engine is installed: install this one.
    Fresh,
    /// This set is newer than the one in use: install it (when the engine is idle).
    Newer,
    /// This very set is the one in use.
    Already,
    /// The one in use stays, and why.
    Keep(Why),
}

impl Adopt {
    /// The decision as the JSON says it (`decided`). Scripts read it, so it is written here and not taken from
    /// how Rust prints the type: renaming a variant does not change it.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Adopt::Fresh => "Fresh",
            Adopt::Newer => "Newer",
            Adopt::Already => "Already",
            Adopt::Keep(Why::NewerThere) => "Keep(NewerThere)",
            Adopt::Keep(Why::SameVersion) => "Keep(SameVersion)",
            Adopt::Keep(Why::DirtyOverClean) => "Keep(DirtyOverClean)",
            Adopt::Keep(Why::Unknown) => "Keep(Unknown)",
        }
    }
}

/// Why the engine in use stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    /// It is newer than this set.
    NewerThere,
    /// It is the same version (built from another commit).
    SameVersion,
    /// This set is a developer's and the one in use is a release's.
    DirtyOverClean,
    /// A version that is not `X.Y.Z[-pre]`: nothing is replaced on a guess.
    Unknown,
}

/// Which set provides the engine: `own` (this front door's) against `in_use`.
pub(crate) fn adopt(own: &Set, in_use: Option<&Set>) -> Adopt {
    let Some(in_use) = in_use else {
        return Adopt::Fresh;
    };
    if own.raw == in_use.raw {
        return Adopt::Already;
    }
    if own.manifest.dirty && !in_use.manifest.dirty {
        return Adopt::Keep(Why::DirtyOverClean);
    }
    match compare(&own.manifest.engine, &in_use.manifest.engine) {
        Some(Ordering::Greater) => Adopt::Newer,
        Some(Ordering::Less) => Adopt::Keep(Why::NewerThere),
        // A developer replaces their own build of the same version; a release never replaces its twin.
        Some(Ordering::Equal) if own.manifest.dirty => Adopt::Newer,
        Some(Ordering::Equal) => Adopt::Keep(Why::SameVersion),
        None => Adopt::Keep(Why::Unknown),
    }
}

/// Two versions in semver's order (`1.0.0-beta` < `1.0.0` < `1.0.1`); `None` when either is not one.
pub(crate) fn compare(a: &str, b: &str) -> Option<Ordering> {
    let (a_core, a_pre) = version(a)?;
    let (b_core, b_pre) = version(b)?;
    Some(a_core.cmp(&b_core).then_with(|| match (a_pre, b_pre) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => pre_release(x, y),
    }))
}

fn version(v: &str) -> Option<([u64; 3], Option<&str>)> {
    let v = v.split_once('+').map_or(v, |(v, _)| v);
    let (core, pre) = match v.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (v, None),
    };
    let mut parts = core.split('.').map(|n| n.parse::<u64>().ok());
    let triple = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some((triple, pre))
}

/// Pre-releases by identifier: numbers numerically and below words, words in ASCII order, more identifiers later.
fn pre_release(a: &str, b: &str) -> Ordering {
    let mut ai = a.split('.');
    let mut bi = b.split('.');
    loop {
        match (ai.next(), bi.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(n), Ok(m)) => n.cmp(&m),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

/// Copies `set` into `engines/<its name>`, every file checked against the manifest's size and sha256, staged as
/// `.<name>.partial` and renamed into place, so a copy is whole or absent. A copy already there whose manifest is
/// the set's is kept as it is. `std::fs::copy` follows the links of Doze.app's set and clones on APFS (no disk
/// cost); the programs' signatures are inside them, so they survive the copy.
pub(crate) fn copy(set: &Set, engines: &Path) -> Result<PathBuf, String> {
    let name = set.name();
    let dest = engines.join(&name);
    if std::fs::read(dest.join(MANIFEST)).is_ok_and(|m| m == set.raw) {
        return Ok(dest);
    }
    let partial = engines.join(format!(".{name}.partial"));
    let _ = std::fs::remove_dir_all(&partial);
    let made = fill(set, &partial).and_then(|()| {
        if dest.exists() {
            std::fs::remove_dir_all(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
        }
        std::fs::rename(&partial, &dest).map_err(|e| format!("{}: {e}", dest.display()))
    });
    if made.is_err() {
        let _ = std::fs::remove_dir_all(&partial);
    }
    made.map(|()| dest)
}

fn fill(set: &Set, partial: &Path) -> Result<(), String> {
    doze_os::fs::create_private(partial).map_err(|e| format!("{}: {e}", partial.display()))?;
    for (file, entry) in &set.manifest.files {
        let (from, to) = (set.dir.join(file), partial.join(file));
        std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
        let bytes = std::fs::read(&to).map_err(|e| format!("{}: {e}", to.display()))?;
        let sha = hex::encode(Sha256::digest(&bytes));
        if bytes.len() as u64 != entry.bytes || !sha.eq_ignore_ascii_case(&entry.sha256) {
            return Err(format!(
                "{} is not the file its manifest names ({} bytes, sha256 {sha}; the manifest says {} bytes, {}): \
                 the set was changed after it was built",
                from.display(),
                bytes.len(),
                entry.bytes,
                entry.sha256
            ));
        }
    }
    if set.manifest.files.contains_key(DAEMON) && !set.manifest.files.contains_key(DAEMON_BEFORE) {
        link_for_older_programs(partial)?;
    }
    let manifest = partial.join(MANIFEST);
    std::fs::write(&manifest, &set.raw).map_err(|e| format!("{}: {e}", manifest.display()))
}

/// The daemon's old name in a copy, as a link to it. A program from before the new name (another front door, not upgraded
/// yet) writes the job for whatever copy is in use, by the name it knows, at any of its commands: with nothing there
/// launchd would hold the engine's socket for a daemon it cannot start.
#[cfg(unix)]
fn link_for_older_programs(copy: &Path) -> Result<(), String> {
    let link = copy.join(DAEMON_BEFORE);
    std::os::unix::fs::symlink(DAEMON, &link).map_err(|e| format!("{}: {e}", link.display()))
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)] // WHY: the Unix one can fail
fn link_for_older_programs(_: &Path) -> Result<(), String> {
    Ok(())
}

/// Removes every copy but `keep` (and any copy left half made). Returns what went.
pub(crate) fn prune(engines: &Path, keep: &[&str]) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(engines) else {
        return Vec::new();
    };
    let mut gone = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if !path.is_dir() || keep.contains(&name.as_str()) {
            continue;
        }
        if std::fs::remove_dir_all(&path).is_ok() {
            gone.push(path);
        }
    }
    gone.order();
    gone
}

/// What the installs keep about the copies (`engine/state.json`). The launchd job's plist says which copy runs;
/// this says which one was before it, which one waits for the engine to be idle, and which front doors installed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct State {
    /// The copy the job runs, as the last install left it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_use: Option<String>,
    /// The copy before it: one step back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    /// A newer copy, made while containers ran: it is switched to when the engine is next idle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<String>,
    /// The front doors that installed the engine here (`dzc`, `doze`), each with the set it carries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doors: Vec<Door>,
    /// Uninstalled on purpose: nothing sets the engine up again by itself (the app's start, `dzc`'s first run, a
    /// stack's container) until `install` clears it. Read by every front door (`doze_containers_client::uninstalled`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uninstalled: Option<Gone>,
}

/// When the engine was uninstalled, and through which front door (`doze`, `dzc`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Gone {
    pub at_ms: u64,
    pub by: String,
}

/// A front door that installed the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Door {
    /// `dzc` or `doze`.
    pub program: String,
    /// The set it carries.
    pub set: PathBuf,
}

impl State {
    pub(crate) fn read(engines: &Path) -> State {
        std::fs::read(engines.join(STATE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Why the record under `engines` cannot be read, when there is one.
    pub(crate) fn unread(engines: &Path) -> Option<String> {
        let at = engines.join(STATE);
        let why = match std::fs::read(&at) {
            Ok(text) => serde_json::from_slice::<State>(&text).err()?.to_string(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => e.to_string(),
        };
        Some(format!("{} cannot be read: {why}", at.display()))
    }

    /// Written whole: to a name beside it, then renamed.
    pub(crate) fn write(&self, engines: &Path) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        doze_os::fs::create_private(engines).map_err(|e| format!("{}: {e}", engines.display()))?;
        let (tmp, path) = (engines.join(".state.json.new"), engines.join(STATE));
        std::fs::write(&tmp, text)
            .and_then(|()| std::fs::rename(&tmp, &path))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Records that `program` installed from `set` (once per program; its set as it is now).
    pub(crate) fn door(&mut self, program: &str, set: &Path) {
        self.doors.retain(|d| d.program != program);
        self.doors.push(Door {
            program: program.to_owned(),
            set: set.to_path_buf(),
        });
    }

    /// The copy `name` is now the one in use; the one that was is one step back, and nothing waits.
    pub(crate) fn switched(&mut self, name: &str) {
        if self.in_use.as_deref() != Some(name) {
            self.previous = self.in_use.take();
        }
        self.in_use = Some(name.to_owned());
        self.pending = None;
    }
}

#[cfg(test)]
#[path = "engine_set_tests.rs"]
pub(crate) mod tests;
