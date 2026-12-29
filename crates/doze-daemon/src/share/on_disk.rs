//! What a project would be told, and what there is, while nobody runs the shared containers. Asking starts no daemon: with
//! the lock such a daemon holds for its whole life, the record is read here and judged by the daemon's own table
//! (`judge.rs`). Nothing is written.

use super::absent::row;
use super::answer::{refused, wanted};
use super::host::No;
use super::judge::{Agreed, Verdict, Wanted, judge};
use super::kept::Kept;
use super::store::{Shared, Store};
use super::{project, words};
use crate::LockHolder;
use crate::container::truth::{Seen, shown};
use doze_config::SharedSettings;
use doze_control::{
    Error, InstanceView, Op, Response, ShareAnswer, ShareDiffers, ShareProject, ShareView,
    UnseenVolume,
};
use doze_engine::State;
use doze_fs::fs::RealFs;
use std::path::Path;

/// What `share.join` with `check` would answer `project` about the container `name` with these `settings` (`None`: as it
/// is now), under the doze home `home`. `None`: a daemon runs or starts, and is to be asked instead.
///
/// It is what that daemon says, but for the address, which is empty, and for a port that names lead to on a machine where
/// they all lead to 127.0.0.1: whether another program has that one is seen by the daemon alone. It blocks, for as long as
/// the disk needs, and `lsof` when a port is taken.
#[must_use]
pub fn judge_on_disk(
    home: &Path,
    project: &ShareProject,
    name: &str,
    settings: Option<&SharedSettings>,
) -> Option<Result<ShareAnswer, Error>> {
    in_folder(
        home,
        doze_projects::shared::key(home).dir(),
        project,
        name,
        settings,
    )
}

/// [`judge_on_disk`] with the record in the state folder `dir`.
fn in_folder(
    home: &Path,
    dir: &Path,
    project: &ShareProject,
    name: &str,
    settings: Option<&SharedSettings>,
) -> Option<Result<ShareAnswer, Error>> {
    let judged = wanted(project, name, settings.cloned(), Agreed::No).and_then(|w| {
        let read = match crate::look(dir) {
            // The lock is let go before anything that may take long: a daemon that starts waits a moment for it.
            Ok(lock) => {
                let read = read(dir, &w);
                drop(lock);
                read
            }
            Err(LockHolder::Named { .. } | LockHolder::Unnamed) => return Ok(None),
            Err(_) => Err(ReadNo::Other(No::Why(words::not_here(
                name,
                words::NO_LOCK,
            )))),
        };
        let told = match read {
            Ok(found) => free(name, found, home, &w),
            Err(ReadNo::Differs(mut differs, is)) => {
                differs.unseen = unseen(home, &w, &is);
                Err(No::Differs(differs))
            }
            Err(ReadNo::Other(no)) => Err(no),
        };
        told.map(Some).map_err(|no| refused(no, &w))
    });
    let said = match judged {
        Ok(None) => return None,
        Ok(Some(share)) => Response {
            ok: true,
            share: Some(share),
            ..Response::default()
        },
        Err(refused) => refused.into(),
    };
    Some(ShareAnswer::of(Op::ShareJoin, said))
}

/// What the record says of one that `w` gets.
struct Found {
    data: String,
    /// Its ports on 127.0.0.1, when its projects were told any.
    told: Vec<u16>,
    /// What it is made with, when that would change.
    was: Option<Kept>,
}

/// Why `w` does not get it.
enum ReadNo {
    /// What it is made with is there too: which volumes that has is asked without the lock.
    Differs(ShareDiffers, Box<Kept>),
    Other(No),
}

impl From<String> for ReadNo {
    fn from(why: String) -> ReadNo {
        ReadNo::Other(why.into())
    }
}

/// The volumes it would lose sight of. It may take a moment.
fn unseen(home: &Path, w: &Wanted, is: &Kept) -> Vec<UnseenVolume> {
    let Some(asked) = &w.settings else {
        return Vec::new();
    };
    let there = asked.instance(&w.name).ok();
    let there = there.and_then(|i| super::maker::there(home, &i));
    super::unseen::of(there.as_ref(), &w.name, is, asked)
}

fn read(dir: &Path, w: &Wanted) -> Result<Found, ReadNo> {
    if let Some(s) = &w.settings {
        s.instance(&w.name)?;
    }
    let users = Store::open(RealFs, dir).users();
    let mut users = (*users.map_err(|why| words::not_here(&w.name, &why))?).clone();
    let found = users.get(&w.name).map_or_else(
        || Found {
            data: String::new(),
            told: Vec::new(),
            was: None,
        },
        |s| Found {
            data: s.data.clone(),
            told: match s.projects.is_empty() {
                true => Vec::new(),
                false => s.on_loopback().collect(),
            },
            was: None,
        },
    );
    let is = users.get(&w.name).map(|s| s.settings.clone());
    match judge(&mut users, w, &project::gone).map_err(|no| ReadNo::Other(No::of(no, &w.name)))? {
        Verdict::Differs(differs) => {
            Err(ReadNo::Differs(differs, Box::new(is.unwrap_or_default())))
        }
        Verdict::Change { .. } => Ok(Found { was: is, ..found }),
        Verdict::New | Verdict::Same { .. } => Ok(found),
    }
}

/// Its port is its own to have, or nobody's yet.
fn free(name: &str, found: Found, home: &Path, w: &Wanted) -> Result<ShareView, No> {
    let mut told = found.told.into_iter();
    if let Some(port) = told.find(|p| !super::listed::nobody_has(*p)) {
        let holder = crate::held::who_else((port, true), None, doze_projects::shared::NAME);
        let why = words::port_taken(port, holder.as_deref());
        return Err(No::Why(words::not_here(name, &why)));
    }
    Ok(ShareView {
        data: found.data,
        unseen: found.was.map_or_else(Vec::new, |is| unseen(home, w, &is)),
        ..ShareView::default()
    })
}

/// The shared containers while no daemon runs them.
#[derive(Debug, Clone, Default)]
pub struct OnDisk {
    /// By name, as the daemon would list them: asleep, or with `last_error` one that cannot be used. After a crash they are
    /// `unknown` instead of asleep: a container goes on running without its daemon.
    pub instances: Vec<InstanceView>,
    /// The last daemon did not get to stop.
    pub crashed: bool,
}

/// The shared containers under the doze home `home`, as the record has them. `None`: a daemon runs or starts, and is to be
/// asked instead. Nothing is written or started. An error is a sentence: the record cannot be read.
///
/// Whether another program has the port of one is not looked at: only the daemon, which would listen there, says that.
#[must_use]
pub fn list_on_disk(home: &Path) -> Option<Result<OnDisk, String>> {
    let named = crate::entry::host_has_names(home);
    listed_in(doze_projects::shared::key(home).dir(), named)
}

/// The last `n` things that happened to the shared containers under the doze home `home`, oldest first, from the journal
/// their daemon left. None where it left none.
#[must_use]
pub fn events_on_disk(home: &Path, n: usize) -> Vec<doze_control::Event> {
    let kept = doze_journal::tail(&doze_projects::shared::key(home).journal(), n);
    let kept = kept.unwrap_or_default();
    kept.iter().filter_map(crate::topics::wire_event).collect()
}

/// Whether there is a shared container `name` under the doze home `home`, by the record, whoever runs them. One that a
/// project was refused is not on it. A record that cannot be read says nothing against it.
pub(crate) fn on_record(home: &Path, name: &str) -> bool {
    let users = Store::open(RealFs, doze_projects::shared::key(home).dir()).users();
    users.map_or(true, |users| users.contains_key(name))
}

fn listed_in(dir: &Path, named: bool) -> Option<Result<OnDisk, String>> {
    let _lock = match crate::look(dir) {
        Ok(lock) => lock,
        Err(LockHolder::Named { .. } | LockHolder::Unnamed) => return None,
        Err(_) => return Some(Err(words::NO_LOCK.to_owned())),
    };
    // With the lock nobody writes it now. An orderly stop takes it away.
    let crashed = crate::ctl::RunDir::of(dir).pid_file().exists();
    let read = || {
        let users = Store::open(RealFs, dir).users()?;
        let of = |(name, s): (&String, &Shared)| listed(name, s, named, crashed);
        Ok(OnDisk {
            instances: users.iter().map(of).collect(),
            crashed,
        })
    };
    Some(read())
}

fn listed(name: &str, s: &Shared, named: bool, crashed: bool) -> InstanceView {
    let v = row(name, s, named);
    if let Err(why) = s.settings.read() {
        return InstanceView {
            state: State::Failed.as_str().into(),
            last_error: words::not_here(name, &why),
            ..v
        };
    }
    let seen = if crashed { Seen::Unknown } else { Seen::Asleep };
    InstanceView {
        state: shown(State::Reaped, seen).into(),
        container: seen.word().into(),
        unserved: true,
        ..v
    }
}

#[cfg(test)]
#[path = "on_disk_tests.rs"]
mod tests;
