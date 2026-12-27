//! `shares.json`: which containers are shared, what each is made with, and which projects use it. This file is the one
//! list of them: the daemon starts from it, and nobody edits it. Nothing is given out before it is in it and on the disk.
//! It holds the values of `env`, so only its owner may read it, and nothing here says one.
//!
//! One that is there and cannot be read stops the sharing, and is left as it is: an empty one in its place would move
//! ports that apps were told, and make containers again with whatever the next project asks for.

use super::kept::Kept;
use doze_config::shared_settings::{NOT_A_NAME, valid_name};
use doze_control::ShareProject;
use doze_fs::fs::{Fs, RealFs, read_file, write_durably_private};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

/// The file's name, in the state folder of the daemon that has them.
pub(super) const FILE: &str = doze_projects::shared::RECORD;

/// One shared container. It stays, with its data, until a person deletes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Shared {
    pub settings: Kept,
    /// Its port on 127.0.0.1, once projects were told one there: the settings' own, or a free one when that was taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// The same of each of its ports beside that, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ports: BTreeMap<String, u16>,
    /// Its port at its name, once projects were told the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub named: Option<u16>,
    /// The same of each of its ports beside that, by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub named_ports: BTreeMap<String, u16>,
    /// It was turned off, and stays off when the daemon is started again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    /// The projects that use it, in the order they came.
    pub projects: Vec<ShareProject>,
    /// The folders of those that were told the port on 127.0.0.1 when they started ([`super::reached`]).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub by_port: BTreeSet<String>,
    /// Which data was in it when it was last ready; empty until it was.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data: String,
    /// That data is new, and no connection goes through to it yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shut: Option<Shut>,
}

/// What is known while the data is new.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Shut {
    /// The folders of the projects whose apps are stopped, or never knew the old data.
    pub quiet: BTreeSet<String>,
}

impl Shared {
    /// Its ports on 127.0.0.1.
    pub(super) fn on_loopback(&self) -> impl Iterator<Item = u16> {
        self.port.into_iter().chain(self.ports.values().copied())
    }

    /// Its ports at its name.
    pub(super) fn at_name(&self) -> impl Iterator<Item = u16> {
        let beside = self.named_ports.values().copied();
        self.named.into_iter().chain(beside)
    }

    /// Who uses it: those on the record, less those whose folder is gone. Everybody is told this one list, a person who asks
    /// and a deletion that is asked for alike.
    pub(super) fn users(&self) -> Vec<ShareProject> {
        let here = |p: &&ShareProject| !super::project::gone(&p.dir);
        self.projects.iter().filter(here).cloned().collect()
    }

    /// Those on the record whose folder is gone: they used it, and hold nothing up.
    pub(super) fn once_used(&self) -> Vec<ShareProject> {
        let gone = |p: &&ShareProject| super::project::gone(&p.dir);
        self.projects.iter().filter(gone).cloned().collect()
    }

    /// Whether the project in the folder `dir` uses it.
    pub(super) fn used_by(&self, dir: &str) -> bool {
        self.projects.iter().any(|p| p.dir == dir)
    }
}

/// Every shared container, by its name.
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

    /// What is shared, and who uses it. It may read the file: on a blocking thread.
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
        for s in users.values_mut() {
            let projects = &s.projects;
            s.by_port
                .retain(|dir| projects.iter().any(|p| p.dir == *dir));
        }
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
                "which containers are shared could not be written to {}: {why}",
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
            // Only where: the parser's own words may quote what it read there, a value of `env` among it.
            .map_err(|e| format!("a mistake at line {}, column {}", e.line(), e.column()))
            .and_then(|users| check(&users).map(|()| users)),
        Err(e) => Err(e.to_string()),
    };
    users.map(Arc::new).map_err(|why| {
        format!(
            "{} says which containers are shared, and cannot be read: {why}. Nothing is given out or changed until it can. Put it right; or move it away: what is in a volume with a name stays, and what is not goes when the container is made again. They may get other ports",
            path.display()
        )
    })
}

/// What must hold of every record, whoever wrote the file.
fn check(users: &Users) -> Result<(), String> {
    for (container, shared) in users {
        if !valid_name(container) {
            return Err(format!("{container:?} is {NOT_A_NAME}"));
        }
        let of = |why: String| format!("{container}: {why}");
        let mut dirs = BTreeSet::new();
        for p in &shared.projects {
            if !Path::new(&p.dir).is_absolute() {
                return Err(of(format!("{:?} is not a whole path", p.dir)));
            }
            if !dirs.insert(&p.dir) {
                return Err(of(format!("{} uses it twice", p.dir)));
            }
        }
        if shared.shut.is_some() && shared.data.is_empty() {
            return Err(of("its data is new, and has no id".into()));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
