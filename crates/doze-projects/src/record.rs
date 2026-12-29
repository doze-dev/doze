//! The record each stack keeps between runs (`<home>/projects/<slug>/project.json`), read as Go's `projects.Load`
//! and `projects.List` read it (written by `write.rs`).

use crate::gojson::{self, is};
use doze_order::Order;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

/// The record's file name inside a project's state folder.
pub const FILE_NAME: &str = "project.json";

/// The record version this reader knows. A newer one is read all the same: its unknown fields are kept in `extra`.
pub const SCHEMA: i64 = 1;

/// What is remembered about one stack.
#[derive(Debug, Clone, Default)]
pub struct Project {
    /// The record's version.
    pub schema: i64,
    /// The absolute path of its doze.hcl.
    pub config: String,
    /// The stack's name; empty when none was recorded.
    pub name: String,
    /// When `doze up` last ran for it.
    pub last_up: Option<OffsetDateTime>,
    /// When `doze down` last ran for it.
    pub last_down: Option<OffsetDateTime>,
    /// What was started last time, as the names asked for (their dependencies follow). Empty means everything.
    pub last_set: Vec<String>,
    /// Whether it comes back after a restart; `crate::after_restart` says what each means and alone writes them.
    pub(crate) up_in: String,
    pub(crate) shutdown_at: Option<OffsetDateTime>,
    pub(crate) not_back: String,
    /// Fields a newer doze wrote, as written (their bytes, as Go's `json.RawMessage` keeps them); a save keeps them.
    pub extra: BTreeMap<String, Raw>,
    dir: PathBuf,
}

impl Project {
    /// A record never written: Go's `Load` of a missing file.
    pub(crate) fn fresh(dir: &Path) -> Project {
        Project {
            schema: SCHEMA,
            dir: dir.to_path_buf(),
            ..Project::default()
        }
    }

    /// The project's state folder, which is also its stack key.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// When it was last used: the later of its last up and last down.
    pub fn last_used(&self) -> Option<OffsetDateTime> {
        if self.last_down > self.last_up {
            self.last_down
        } else {
            self.last_up
        }
    }
}

/// Why a record could not be read.
#[derive(Debug)]
pub enum Error {
    /// The file could not be read.
    Io(io::Error),
    /// The file is not a record Go would load.
    Decode(PathBuf, serde_json::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::Decode(path, e) => write!(f, "{}: {e}", path.display()),
        }
    }
}

impl std::error::Error for Error {}

/// Reads the record in `dir`. A project never recorded is `Ok(None)`.
pub fn load(dir: &Path) -> Result<Option<Project>, Error> {
    let path = dir.join(FILE_NAME);
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            let why = format!("{} cannot be read: {e}", path.display());
            return Err(Error::Io(io::Error::new(e.kind(), why)));
        }
    };
    let mut p = decode_bytes(&bytes).map_err(|e| Error::Decode(path, e))?;
    p.dir = dir.to_path_buf();
    p.mend_folder();
    Ok(Some(p))
}

/// Whether a daemon ever ran with the state folder `dir`, as far as that says: its log, an `up` on its record, or something
/// of a block; a record that cannot be read may say so. A command that only looked, or a `down`, leaves none of them.
#[must_use]
pub fn ever_ran(dir: &Path) -> bool {
    let key = crate::StackKey::new(dir);
    let up = || load(key.dir()).map_or(true, |p| p.is_some_and(|p| p.last_up.is_some()));
    key.log_file().exists()
        || !crate::moved::held_in(key.dir()).is_empty()
        || (key.record().exists() && up())
}

/// The keys Go's record knows and doze's own for a restart, matched exactly as Go matches them when it sets the rest aside.
const KNOWN: [&str; 9] = [
    "schema",
    "config",
    "name",
    "last_up",
    "last_down",
    "last_set",
    "up_in",
    "shutdown_at",
    "not_back",
];

/// A field a newer doze wrote: its value's bytes as they are in the file (invalid UTF-8 and lone surrogate escapes
/// included, as Go keeps them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Raw(pub(crate) Vec<u8>);

impl Raw {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// The value as text (bytes that are not UTF-8 shown as U+FFFD).
    pub fn get(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.0)
    }
}

/// Decodes a record's text as Go's `json.Unmarshal` does, keeping the keys it does not know.
pub fn decode(text: &str) -> serde_json::Result<Project> {
    decode_bytes(text.as_bytes())
}

/// [`decode`] of a file's bytes: invalid UTF-8 and lone surrogates are read as U+FFFD for the fields this doze knows,
/// and kept byte for byte in the fields it does not.
pub fn decode_bytes(bytes: &[u8]) -> serde_json::Result<Project> {
    let mut p = Project::default();
    let lossy = String::from_utf8_lossy(bytes);
    let text = gojson::mend_surrogates(&lossy);
    let pairs = gojson::object(&text)?.unwrap_or_default();
    let raw = crate::rawscan::members(bytes).filter(|m| m.len() == pairs.len());
    for (n, (key, val)) in pairs.into_iter().enumerate() {
        field(&key, val, &mut p)?;
        if !KNOWN.contains(&key.as_str()) {
            let kept = raw.as_ref().and_then(|r| r.get(n)).copied();
            let kept = kept.unwrap_or_else(|| val.get().as_bytes());
            p.extra.insert(key, Raw(kept.to_vec()));
        }
    }
    Ok(p)
}

fn field(key: &str, raw: &serde_json::value::RawValue, p: &mut Project) -> serde_json::Result<()> {
    if is(key, "schema") {
        set(&mut p.schema, gojson::value(raw)?);
    } else if is(key, "config") {
        set(&mut p.config, gojson::value(raw)?);
    } else if is(key, "name") {
        set(&mut p.name, gojson::value(raw)?);
    } else if is(key, "last_up") {
        set(&mut p.last_up, gojson::time(raw)?.map(Some));
    } else if is(key, "last_down") {
        set(&mut p.last_down, gojson::time(raw)?.map(Some));
    } else if is(key, "last_set") {
        p.last_set = gojson::strings(raw)?;
    } else if is(key, "up_in") {
        set(&mut p.up_in, gojson::value(raw)?);
    } else if is(key, "shutdown_at") {
        set(&mut p.shutdown_at, gojson::time(raw)?.map(Some));
    } else if is(key, "not_back") {
        set(&mut p.not_back, gojson::value(raw)?);
    }
    Ok(())
}

fn set<T>(slot: &mut T, v: Option<T>) {
    if let Some(v) = v {
        *slot = v;
    }
}

/// Whether the state folder `dir` is one of those that [`list`] goes through, and not a folder that a person chose.
pub fn is_among(home: &Path, dir: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let dir = real(dir);
    crate::paths::project_dirs(home)
        .iter()
        .any(|d| real(d) == dir)
}

/// Every recorded project under `home`, most recently used first (ties keep folder-name order). A record that cannot
/// be read is skipped: one bad file must not hide the rest. A home with no projects folder lists none.
pub fn list(home: &Path) -> Vec<Project> {
    let mut out: Vec<Project> = crate::paths::project_dirs(home)
        .into_iter()
        .filter(|d| d.join(FILE_NAME).symlink_metadata().is_ok())
        .filter_map(|d| load(&d).ok().flatten())
        .collect();
    out.order_by_key(|p| std::cmp::Reverse(p.last_used()));
    out
}
