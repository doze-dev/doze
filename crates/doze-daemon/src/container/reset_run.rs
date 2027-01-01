//! A reset of a container block, asked of the engine: what it would delete ([`ContainerPlanner::reset_plan`]) and the
//! deleting ([`ContainerPlanner::reset`]). `reset.rs` says which is whose.
//!
//! Every step may be the last (the daemon killed, the engine gone), and is safe to do again: one already done answers
//! "no such container" or "no such volume". The record of the reset is written before the first of them and
//! holds the volumes by name, because the unnamed ones are known only from the container, which goes first.
//!
//! For the same reason the names a person agreed to lose are kept until a reset is done: an unnamed volume is one of the
//! block's only while its container is there, and doze makes that again by itself when the block changes.

use super::ContainerPlanner;
use super::engine::{all_volumes, connect_within, inspect, said};
use super::reset::{
    AT_WORK, Found, Has, LOOKS_AT_IT, NotReset, Refusal, never_ran, sort, sort_owed,
};
use crate::reset_note::Owed;
use doze_containers_client::Client;
use doze_containers_proto::ErrorCode;
use doze_containers_proto::control::{ContainerView, Op};
use std::time::{Duration, Instant};

impl ContainerPlanner {
    /// What a reset would delete and leave now; it changes nothing and wakes nothing. `owed`: what a reset cut short
    /// still has to delete; `shared`: see `look`. `Err`: why a reset would delete nothing.
    pub(crate) fn reset_plan(&self, owed: &Owed, shared: bool) -> Result<Found, String> {
        self.look(owed, shared).map(|(_, found)| found)
    }

    /// A person agreed to lose these: the unnamed volumes among them are the block's though their container has gone.
    pub(crate) fn agreed_to(&self, names: &[String]) {
        names.clone_into(&mut crate::lock(&self.agreed));
    }

    /// `shared`: another project that shares it all, or another block that made something of its names, refuses the reset.
    /// One that was agreed to here before is finished
    /// whoever has come since: nothing of theirs can have started on it (`crate::reset_note`).
    fn look(&self, owed: &Owed, shared: bool) -> Result<(Client, Found), String> {
        if let Some(why) = self.uninstalled() {
            return Err(why);
        }
        if let Some(why) = shared.then(|| self.not_to_reset()).flatten() {
            return Err(why);
        }
        let mut owed = owed.clone();
        owed.volumes
            .extend(crate::lock(&self.agreed).iter().cloned());
        // Those of a container that went, whose next one is not made yet.
        owed.volumes.extend(super::kept::names(
            self.first.folder(),
            &self.want.container,
        )?);
        owed.volumes.extend(super::last::names(
            self.first.folder(),
            &self.want.container,
        ));
        let mut c = connect_within(&self.socket, self.says_within)?;
        let making = self.prepared().is_none();
        let its = &self.want.container;
        let named = owed.containers.iter().filter(|n| *n != its);
        let all: Vec<&String> = [its].into_iter().chain(named).collect();
        let from = Instant::now();
        loop {
            let has = has(&mut c, all.iter().copied())?;
            if let Some(why) = shared.then(|| self.anothers(&has)).flatten() {
                return Err(why);
            }
            match sort(&self.want, &has, &owed) {
                Ok(mut found) => {
                    let volumes = crate::lock(&self.volumes);
                    found.fresh = never_ran(&self.want, &has, &volumes.made, making);
                    drop(volumes);
                    return Ok((c, found));
                }
                Err(Refusal::InUse { by, .. })
                    if from.elapsed() < goes_within(&mut c, &by, its) =>
                {
                    std::thread::sleep(BETWEEN);
                }
                Err(refusal) => return Err(refused(&mut c, its, &refusal)),
            }
        }
    }

    /// Deletes what a reset still `owed` when the stack had another name, and nothing else: what the block has under its
    /// name now is not looked at, and may run.
    pub(crate) fn reset_old_name(&self, owed: &Owed) -> Result<Found, NotReset> {
        let look = || {
            if let Some(why) = self.uninstalled() {
                return Err(why);
            }
            let mut c = connect_within(&self.socket, self.says_within)?;
            let has = has(&mut c, owed.containers.iter())?;
            match sort_owed(&self.want, &has, owed) {
                Ok(found) => Ok((c, found)),
                Err(refusal) => Err(refused(&mut c, &self.want.container, &refusal)),
            }
        };
        let (mut c, found) = look().map_err(NotReset::midway)?;
        delete(&mut c, &found).map_err(NotReset::midway)?;
        Ok(found)
    }

    /// Deletes the container and the volumes that are the block's, and answers what went and what was left. `begin` is
    /// given what was found, may refuse it, writes the record of the reset and tells the tasks; nothing is deleted before
    /// it, and nothing when it fails. `shared`: see `look`. Nothing can make the container ready meanwhile, and the next start makes it, and
    /// its volumes, new.
    pub(crate) fn reset(
        &self,
        owed: &Owed,
        shared: bool,
        begin: &mut dyn FnMut(&Found) -> Result<(), String>,
    ) -> Result<Found, NotReset> {
        // Held to the end: `prepare` waits here, and one that was making the container ends first.
        let _held = crate::lock(&self.work);
        // And nobody looks into its volumes: that has them open.
        let _looks = crate::lock(&self.looks);
        let (mut c, found) = self.look(owed, shared).map_err(NotReset::before)?;
        begin(&found).map_err(NotReset::before)?;
        self.forget();
        delete(&mut c, &found).map_err(NotReset::midway)?;
        self.heard(super::truth::Seen::Gone);
        crate::lock(&self.agreed).clear();
        Ok(found)
    }
}

/// How often the engine is looked at again while a container that is no other's has the volumes.
const BETWEEN: Duration = Duration::from_millis(50);
/// How long, when the block's container was made again, or one went, between the look at the containers and the one at the
/// volumes.
const MADE_AGAIN: Duration = Duration::from_secs(1);
/// How long doze's own look into the volumes is waited for. It comes by itself after a first start that was cut short, which
/// is just when a person is told to reset.
const LOOKED: Duration = Duration::from_secs(20);

/// How long to wait for the container `by` to let go of the volumes of `its`. Zero: it is for a person to end.
fn goes_within(c: &mut Client, by: &str, its: &str) -> Duration {
    match inspect(c, by) {
        Ok(None) => MADE_AGAIN,
        Ok(Some(v)) if v.name == its => MADE_AGAIN,
        Ok(Some(v)) if looks(&v, its) => LOOKED,
        _ => Duration::ZERO,
    }
}

/// `v` is doze's own look into the volumes of `its`, and no copy that somebody asked for.
fn looks(v: &ContainerView, its: &str) -> bool {
    v.name == doze_backup::helper(its) && v.request.labels.contains_key(doze_backup::LOOKS)
}

/// What the engine has: its volumes, and the containers `named`.
fn has<'a>(c: &mut Client, named: impl Iterator<Item = &'a String>) -> Result<Has, String> {
    let mut containers = Vec::new();
    for name in named {
        containers.extend(inspect(c, name)?);
    }
    Ok(Has {
        volumes: all_volumes(c)?,
        containers,
    })
}

/// Each container stopped and removed, then its volumes, then a look that they are gone.
fn delete(c: &mut Client, found: &Found) -> Result<(), String> {
    for (id, name) in &found.containers {
        // Stopped first, so a database closes its files and nothing writes while it goes.
        let stop = Op::ContainerStop {
            container: id.clone(),
            grace_secs: None,
        };
        unless_gone(c, stop, &format!("stopping {name}"), "")?;
        // Its unnamed volumes are not left to the engine: it would take one that another container mounts by name.
        let remove = Op::ContainerRemove {
            container: id.clone(),
            force: true,
            volumes: false,
        };
        unless_gone(c, remove, &format!("removing {name}"), "")?;
    }
    for name in &found.owed.volumes {
        let op = Op::VolumeRemove { name: name.clone() };
        let unknown = format!("it is not known whether the volume {name} was removed");
        unless_gone(c, op, &format!("volume {name} was not removed"), &unknown)?;
    }
    if found.owed.volumes.is_empty() {
        return Ok(());
    }
    let left: Vec<String> = all_volumes(c)?
        .into_iter()
        .map(|v| v.name)
        .filter(|n| found.owed.volumes.contains(n))
        .collect();
    if left.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the containers engine still has the volume {} after removing it",
            left.join(", ")
        ))
    }
}

/// Asks for `op`; one with nothing left to do (already stopped, no such container or volume) is done. `failed`: what a
/// refusal means. `unknown`: what is said when the engine is not heard any more, for it may do it all the same.
fn unless_gone(c: &mut Client, op: Op, failed: &str, unknown: &str) -> Result<(), String> {
    match c.call(op) {
        Ok(_) => Ok(()),
        Err(f) if matches!(f.code, ErrorCode::Unchanged | ErrorCode::NotFound) => Ok(()),
        Err(f) if c.is_lost() && !unknown.is_empty() => Err(said(unknown, &f)),
        Err(f) => Err(said(failed, &f)),
    }
}

/// The sentence for a refusal to reset the block of `container`, with the way on.
fn refused(c: &mut Client, container: &str, refusal: &Refusal) -> String {
    match refusal {
        Refusal::Elses(who) => who.refusal("container", container),
        Refusal::NotOurs(name) => format!(
            "the container {name} was not made by this block: rename one of the two, or remove it with `doze containers rm {name}`"
        ),
        Refusal::InUse { volume, by } => {
            let name = match inspect(c, by) {
                Ok(Some(v)) if looks(&v, container) => return LOOKS_AT_IT.to_owned(),
                Ok(Some(v)) => v.name,
                _ => by.chars().take(12).collect(),
            };
            if name == doze_backup::helper(container) {
                return AT_WORK.to_owned();
            }
            format!(
                "the volume {volume} is mounted by the container {name} too: remove that one first (`doze containers rm {name}`)"
            )
        }
    }
}
