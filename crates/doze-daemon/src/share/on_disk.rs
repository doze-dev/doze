//! What a project would be told while nobody runs the shared containers. Asking what would be said starts no daemon: with
//! the lock such a daemon holds for its whole life, the record is read here and judged by the daemon's own table
//! (`judge.rs`). Nothing is written.

use super::answer::{refused, wanted};
use super::host::No;
use super::judge::{Verdict, Wanted, judge};
use super::store::Store;
use super::{project, words};
use crate::LockHolder;
use doze_config::SharedSettings;
use doze_control::{Error, Op, Response, ShareAnswer, ShareProject, ShareView};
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
        doze_projects::shared::key(home).dir(),
        project,
        name,
        settings,
    )
}

/// [`judge_on_disk`] with the record in the state folder `dir`.
fn in_folder(
    dir: &Path,
    project: &ShareProject,
    name: &str,
    settings: Option<&SharedSettings>,
) -> Option<Result<ShareAnswer, Error>> {
    let judged = wanted(project, name, settings.cloned(), false).and_then(|w| {
        let read = match crate::look(dir) {
            // The lock is let go before anything that may take long: a daemon that starts waits a moment for it.
            Ok(lock) => {
                let read = read(dir, &w);
                drop(lock);
                read
            }
            Err(LockHolder::Named { .. } | LockHolder::Unnamed) => return Ok(None),
            Err(_) => Err(No::Why(words::not_here(name, words::NO_LOCK))),
        };
        let told = read.and_then(|found| free(name, found));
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
    /// Its port on 127.0.0.1, when its projects were told one.
    told: Option<u16>,
}

fn read(dir: &Path, w: &Wanted) -> Result<Found, No> {
    if let Some(s) = &w.settings {
        s.instance(&w.name)?;
    }
    let users = Store::open(RealFs, dir).users();
    let mut users = (*users.map_err(|why| words::not_here(&w.name, &why))?).clone();
    let found = users.get(&w.name).map_or_else(
        || Found {
            data: String::new(),
            told: None,
        },
        |s| Found {
            data: s.data.clone(),
            told: s.port.filter(|_| !s.projects.is_empty()),
        },
    );
    match judge(&mut users, w, &project::gone).map_err(|no| No::of(no, &w.name))? {
        Verdict::Differs(differs) => Err(No::Differs(differs)),
        Verdict::New | Verdict::Same { .. } | Verdict::Change { .. } => Ok(found),
    }
}

/// Its port is its own to have, or nobody's yet.
fn free(name: &str, found: Found) -> Result<ShareView, No> {
    if let Some(port) = found.told.filter(|p| !super::listed::nobody_has(*p)) {
        let holder = crate::held::who_else(port, None, doze_projects::shared::NAME);
        let why = words::port_taken(port, holder.as_deref());
        return Err(No::Why(words::not_here(name, &why)));
    }
    Ok(ShareView {
        data: found.data,
        ..ShareView::default()
    })
}

#[cfg(test)]
#[path = "on_disk_tests.rs"]
mod tests;
