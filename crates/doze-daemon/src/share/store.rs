//! `shares.json`: which containers are shared, and who has a part of each. This file is the one list of them: the daemon
//! starts from it, and nobody edits it. Nothing is given out before it is in it and on the disk. It holds passwords, so only its owner may read it, and
//! nothing here prints one.
//!
//! One that is there and cannot be read stops the sharing, and is left as it is: an empty one in its place would give
//! each stack another password, and a number that may be somebody else's.

use super::state::Phase;
use doze_config::shared_image::SharedImage;
use doze_fs::fs::{Fs, RealFs, read_file, write_durably_private};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

/// The file's name, in the state folder of the daemon that has them.
pub(super) const FILE: &str = "shares.json";

/// The longest name a stack may have here: a DNS label's, and as long as a name in Postgres may be. It cuts a longer one
/// off, and two that differ only after that would be one database.
const NAME_MOST: usize = 63;

/// One stack's part of one container.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub stack: String,
    /// The folder of the project that asked for it.
    pub dir: String,
    /// No other part of this container has it.
    pub number: u32,
    pub password: String,
    pub phase: Phase,
    /// Why the last command for it did not end well, without the password; empty once one has.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

/// Without the password.
impl std::fmt::Debug for Record {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Record")
            .field("stack", &self.stack)
            .field("dir", &self.dir)
            .field("number", &self.number)
            .field("phase", &self.phase)
            .field("why", &self.why)
            .finish_non_exhaustive()
    }
}

/// One shared container. It is there while a project has a part of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Shared {
    /// Its image, as [`SharedImage`] says it: two spellings of one image are one container.
    pub image: String,
    /// Its port on 127.0.0.1, once projects were told one there: the engine's own, or a free one when that was taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Its port at its name, once projects were told the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub named: Option<u16>,
    /// It was turned off, and stays off when the daemon is started again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    /// The parts, in the order they were asked for.
    pub parts: Vec<Record>,
}

/// Every shared container, by its key: its first name in `<key>.shared.doze`, and its name in the engine.
pub(super) type Users = BTreeMap<String, Shared>;

/// The file, and what it holds.
#[derive(Debug)]
pub(super) struct Store<F: Fs = RealFs> {
    fs: F,
    path: PathBuf,
    /// Held while the file is written, so each change is made to what the last one left. `true` after a write that failed:
    /// what it left may not outlive a power cut, so the next change writes even when it changes nothing.
    writing: Mutex<bool>,
    held: RwLock<Result<Arc<Users>, String>>,
}

impl<F: Fs> Store<F> {
    /// The file in the state folder `dir`. One that cannot be read is said by each use of it, and read again then.
    pub(super) fn open(fs: F, dir: &Path) -> Store<F> {
        let path = dir.join(FILE);
        let held = RwLock::new(read(&fs, &path));
        Store {
            fs,
            path,
            writing: Mutex::new(false),
            held,
        }
    }

    /// What was last read or written, without a look at the disk.
    pub(super) fn held(&self) -> Result<Arc<Users>, String> {
        crate::read(&self.held).clone()
    }

    /// What is shared, and who has a part. It may read the file: on a blocking thread.
    ///
    /// # Errors
    /// The file is there and cannot be read.
    pub(super) fn users(&self) -> Result<Arc<Users>, String> {
        match self.held() {
            Ok(users) => Ok(users),
            Err(_) => {
                let _writing = crate::lock(&self.writing);
                self.again()
            }
        }
    }

    /// What is held, or what the file says now when it could not be read before.
    fn again(&self) -> Result<Arc<Users>, String> {
        if let Ok(users) = self.held() {
            return Ok(users);
        }
        let now = read(&self.fs, &self.path);
        *crate::write(&self.held) = now.clone();
        now
    }

    /// Makes `change` to what is held, and writes it down before anybody sees it. An error of `change`
    /// changes nothing; after one of the disk, what the file holds is what counts. It waits for the disk: on a blocking thread.
    ///
    /// # Errors
    /// `change`'s own; the file cannot be read, or cannot be written.
    pub(super) fn change<R>(
        &self,
        change: impl FnOnce(&mut Users) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut failed = crate::lock(&self.writing);
        let before = self.again()?;
        let mut users = (*before).clone();
        let made = change(&mut users)?;
        if users != *before || *failed {
            let saved = self.save(&users);
            *failed = saved.is_err();
            // After a failure the new file may be in its place or not: what is there is what counts.
            *crate::write(&self.held) = match saved {
                Ok(()) => Ok(Arc::new(users)),
                Err(_) => read(&self.fs, &self.path),
            };
            saved?;
        }
        Ok(made)
    }

    fn save(&self, users: &Users) -> Result<(), String> {
        check(users)?;
        let failed = |why: String| {
            format!(
                "who has a part of the shared containers could not be written to {}: {why}",
                self.path.display()
            )
        };
        let mut bytes = serde_json::to_vec_pretty(users).map_err(|e| failed(e.to_string()))?;
        bytes.push(b'\n');
        write_durably_private(&self.fs, &self.path, &bytes).map_err(|e| failed(e.to_string()))
    }
}

fn read<F: Fs>(fs: &F, path: &Path) -> Result<Arc<Users>, String> {
    let users = match read_file(fs, path) {
        Ok(None) => Ok(Users::new()),
        Ok(Some(bytes)) => serde_json::from_slice::<Users>(&bytes)
            // Only where: the parser's own words may quote what it read there, a password among it.
            .map_err(|e| format!("a mistake at line {}, column {}", e.line(), e.column()))
            .and_then(|users| check(&users).map(|()| users)),
        Err(e) => Err(e.to_string()),
    };
    users.map(Arc::new).map_err(|why| {
        format!(
            "{} says who has a part of the shared containers, and cannot be read: {why}. Nothing is given out or changed until it can. Put it right; or move it away, and each stack gets a new password, and a number that may have been another's",
            path.display()
        )
    })
}

/// What must hold of every record, whoever wrote the file.
fn check(users: &Users) -> Result<(), String> {
    let mut images = BTreeSet::new();
    for (container, shared) in users {
        name(container)?;
        let image = SharedImage::read(&shared.image)?.to_string();
        if image != shared.image {
            return Err(format!("{} is written as {image}", shared.image));
        }
        if !images.insert(image) {
            return Err(format!("{} is there twice", shared.image));
        }
        let (mut stacks, mut numbers) = (BTreeSet::new(), BTreeSet::new());
        for r in &shared.parts {
            name(&r.stack)?;
            if r.number == 0 {
                return Err(format!("{} has the number 0 in {container}", r.stack));
            }
            if r.password.is_empty() || !r.password.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Err(format!(
                    "the password of {} in {container} is not one doze made",
                    r.stack
                ));
            }
            if !stacks.insert(&r.stack) {
                return Err(format!("{} is in {container} twice", r.stack));
            }
            if !numbers.insert(r.number) {
                return Err(format!(
                    "two stacks have the number {} in {container}",
                    r.number
                ));
            }
        }
    }
    Ok(())
}

/// Whether `stack` may name a part. It reaches a shell and a database, always as a value and never as text to run; that
/// it has nothing in it but these letters is so whatever a recipe does with it.
///
/// # Errors
/// What a name may be.
pub(super) fn name(stack: &str) -> Result<(), String> {
    let letters = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    let ok = (1..=NAME_MOST).contains(&stack.len())
        && stack.bytes().all(letters)
        && !stack.starts_with('-')
        && !stack.ends_with('-');
    ok.then_some(()).ok_or_else(|| {
        format!(
            "{stack:?} cannot be the name of a stack that uses a shared container: a to z, 0 to 9 and - inside it, at most {NAME_MOST} of them"
        )
    })
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
