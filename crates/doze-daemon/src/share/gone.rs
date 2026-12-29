//! A shared container deleted, or emptied: the two acts that nobody can take back.
//!
//! One is deleted only when no project uses it. Emptying is what `doze reset` of any container is (`crate::wipe`): its
//! record says first what goes, and the next daemon finishes one that was cut short, before anything starts on what is
//! left. Until it is done an ask waits. Nothing more is needed for the projects: at the next start of the container
//! `fresh.rs` sees data nobody knows, and lets nobody in before they have stopped what uses it.

use super::absent::Absent;
use super::host::{Host, bring};
use super::listed::Listed;
use super::shares::Shares;
use super::words;
use crate::Daemon;
use crate::container::ContainerPlanner;
use crate::unary::failed;
use doze_control::{Request, Response, ShareProject, fault};
use std::sync::Arc;

/// This daemon shares nothing.
const NOTHING: &str = "this daemon shares nothing";

/// The `reset` op on the shared container `name`: everything in it that was `agreed` to is deleted. It keeps its name, its
/// settings and its port.
pub(crate) async fn reset(d: &Daemon, name: &str, agreed: Option<Vec<String>>) -> Response {
    let Some(host) = &d.inner.host else {
        return failed(NOTHING, fault::USAGE);
    };
    let _turn = host.turn(name).await;
    if let Err(no) = known(d, name).await {
        return *no;
    }
    crate::admin::reset(d, name, agreed).await
}

/// The `resetplan` op on it.
pub(crate) async fn reset_plan(d: &Daemon, name: &str) -> Response {
    if let Err(no) = known(d, name).await {
        return *no;
    }
    let mut r = crate::reset_plan::answer(d, name).await;
    if let Some(plan) = &mut r.reset {
        plan.refused = words::in_its_words(name, &plan.refused);
    }
    r
}

/// What the record has of it.
async fn known(d: &Daemon, name: &str) -> Result<Listed, Box<Response>> {
    let Some(shares) = &d.inner.shares else {
        return Err(Box::new(failed(NOTHING, fault::USAGE)));
    };
    match shares.listed(name).await {
        Ok(Some(listed)) => Ok(listed),
        Ok(None) => Err(Box::new(failed(&words::unknown(name), fault::NOT_FOUND))),
        Err(why) => Err(Box::new(failed(&why, ""))),
    }
}

/// The `remove` op: the container out of the daemon, the engine and the record, in this order. Its volumes stay, and are
/// named in the answer; with `wipe` it is emptied first, of what was `agreed` to. A project counts no more once its folder
/// has no doze.hcl and a person let go of it (`release`).
pub(crate) async fn remove(d: &Daemon, req: &Request) -> Response {
    let name = &req.db;
    let (Some(host), Some(shares)) = (&d.inner.host, &d.inner.shares) else {
        return failed(NOTHING, fault::USAGE);
    };
    let _turn = host.turn(name).await;
    let listed = match known(d, name).await {
        Ok(listed) => listed,
        Err(no) => return *no,
    };
    let uses = |p: &&ShareProject| !super::project::released(p, &req.release);
    let users: Vec<ShareProject> = listed.projects.iter().filter(uses).cloned().collect();
    if !users.is_empty() {
        return failed(&words::in_use(name, &users), fault::IN_USE);
    }
    let mut whole = None;
    if req.wipe {
        // What is not here is not looked into, so nobody could be asked about it.
        if let Err(why) = bring(d, host, shares, name).await {
            return failed(&words::not_here(name, &why), "");
        }
        let did = crate::admin::reset(d, name, req.agreed.clone()).await;
        if !did.ok {
            return did;
        }
        whole = did.reset;
    }
    if d.engine().get(name).is_some() {
        let gone = crate::live::remove(d, name).await;
        if !gone.ok {
            return gone;
        }
    }
    let container = match there(d, host, shares, name, &listed) {
        Ok(container) => container,
        Err(why) => return failed(&words::not_gone(name, &why), ""),
    };
    let again = || on_record(host, shares, name, &listed);
    let volumes = match deleted(d, name, container, again).await {
        Ok(stay) => stay,
        Err(why) => return failed(&words::not_gone(name, &why), ""),
    };
    shares.take(name);
    if let Err(why) = shares.drop_unused(name, &req.release).await {
        // On the record it still is, so it comes back.
        let again = shares.readable(name);
        shares.absent(
            name,
            Some(Absent {
                why: why.clone(),
                again,
            }),
        );
        return failed(&why, "");
    }
    shares.absent(name, None);
    Response {
        ok: true,
        result: match &whole {
            Some(_) => words::removed_whole(name),
            None => words::removed(name, &volumes),
        },
        reset: whole,
        ..Response::default()
    }
}

/// Takes `c` off the daemon's list and deletes it in the engine: the volumes that stay. Meanwhile nobody has it on a list, so
/// its name is held, which a daemon that is told to end waits for. One that could not be deleted is this daemon's to stop
/// when it ends: `again` makes another planner of it, for the one before does no more to it. It is still on the record, so
/// the next daemon has it, and it can be asked again.
async fn deleted(
    d: &Daemon,
    name: &str,
    c: Option<Arc<ContainerPlanner>>,
    again: impl FnOnce() -> Result<Option<Arc<ContainerPlanner>>, String>,
) -> Result<Vec<String>, String> {
    let _held = d.claim(name, "removed")?;
    // First: an image still on its way for it would make it again.
    d.inner.containers.remove(name);
    let Some(c) = c else {
        return Ok(Vec::new());
    };
    match doze_os::task::apart("removal", move || c.remove_there()).await {
        Ok(Ok(stay)) => Ok(stay),
        Ok(Err(why)) | Err(why) => {
            if let Ok(Some(left)) = again() {
                d.inner.containers.add(left).await;
            }
            Err(why)
        }
    }
}

/// Its container in the containers engine, where one that could not be here may be all the same.
fn there(
    d: &Daemon,
    host: &Host,
    shares: &Shares,
    name: &str,
    listed: &Listed,
) -> Result<Option<Arc<ContainerPlanner>>, String> {
    match d.inner.containers.of_block(name) {
        Some(c) => Ok(Some(c)),
        None => on_record(host, shares, name, listed),
    }
}

/// The same, made anew from what the record says.
fn on_record(
    host: &Host,
    shares: &Shares,
    name: &str,
    listed: &Listed,
) -> Result<Option<Arc<ContainerPlanner>>, String> {
    let remains = listed.settings.remains().instance(name)?;
    Ok(host.made(&remains, shares)?.container)
}

#[cfg(all(test, unix))]
#[path = "gone_tests.rs"]
mod tests;
