//! A reset of a container block, asked of the engine: what it would delete ([`ContainerPlanner::reset_plan`]) and the
//! deleting ([`ContainerPlanner::reset`]). `reset.rs` says which is whose.
//!
//! Every step may be the last (the daemon killed, the engine gone), and is safe to do again: one already done answers
//! "no such container" or "no such volume". The note that a reset is under way is written before the first of them and
//! holds the volumes by name, because the unnamed ones are known only from the container, which goes first.
//!
//! For the same reason the names a person agreed to lose are kept until a reset is done: an unnamed volume is one of the
//! block's only while its container is there, and doze makes that again by itself when the block changes.

use super::engine::{all_volumes, connect_within, inspect, said};
use super::reset::{Found, NotReset, Owed, Refusal, sort};
use super::{ContainerPlanner, STOP_GRACE_SECS, Want};
use doze_containers_client::Client;
use doze_containers_proto::ErrorCode;
use doze_containers_proto::control::Op;
use std::time::Duration;

/// How long the engine may say nothing to one request of a reset. It answers each when it is done, so this is more than
/// a container's stop, or the removal of a large volume in a VM that had to wake, takes; one that never answers must not
/// hold the name, and every later reset of it, for good.
const SAYS_WITHIN: Duration = Duration::from_secs(60);

impl ContainerPlanner {
    /// What a reset would delete and leave now; it changes nothing and wakes nothing. `owed`: what a reset cut short
    /// still has to delete. `Err`: why a reset would delete nothing.
    pub(crate) fn reset_plan(&self, owed: &Owed) -> Result<Found, String> {
        self.look(owed).map(|(_, found)| found)
    }

    /// A person agreed to lose these: the unnamed volumes among them are the block's though their container has gone.
    pub(crate) fn agreed_to(&self, names: &[String]) {
        names.clone_into(&mut crate::lock(&self.agreed));
    }

    fn look(&self, owed: &Owed) -> Result<(Client, Found), String> {
        if let Some(why) = self.uninstalled() {
            return Err(why);
        }
        if let Some(why) = super::namesake::refusal(&self.home, &self.dir, &self.want) {
            return Err(why);
        }
        let mut owed = owed.clone();
        owed.volumes
            .extend(crate::lock(&self.agreed).iter().cloned());
        let mut c = connect_within(&self.socket, SAYS_WITHIN)?;
        let container = inspect(&mut c, &self.want.container)?;
        let all = all_volumes(&mut c)?;
        match sort(&self.want, container.as_ref(), &all, &owed) {
            Ok(found) => Ok((c, found)),
            Err(refusal) => Err(refused(&mut c, &refusal)),
        }
    }

    /// Deletes the container and the volumes that are the block's, and answers what went and what was left. `begin` is
    /// given what was found, may refuse it, and writes the note that the reset is under way; nothing is deleted before
    /// it, and nothing when it fails. Nothing can make the container ready meanwhile, and the next start makes it, and
    /// its volumes, new.
    pub(crate) fn reset(
        &self,
        owed: &Owed,
        begin: &mut dyn FnMut(&Found) -> Result<(), String>,
    ) -> Result<Found, NotReset> {
        // Held to the end: `prepare` waits here, and one that was making the container ends first.
        let mut ready = crate::lock(&self.ready);
        let (mut c, found) = self.look(owed).map_err(NotReset::before)?;
        begin(&found).map_err(NotReset::before)?;
        *ready = None;
        delete(&mut c, &self.want, &found).map_err(NotReset::midway)?;
        self.heard(super::truth::Seen::Gone);
        crate::lock(&self.agreed).clear();
        Ok(found)
    }
}

/// The container stopped and removed, then its volumes, then a look that they are gone.
fn delete(c: &mut Client, want: &Want, found: &Found) -> Result<(), String> {
    if let Some(id) = &found.container {
        // Stopped first, so a database closes its files and nothing writes while it goes.
        let stop = Op::ContainerStop {
            container: id.clone(),
            grace_secs: Some(STOP_GRACE_SECS),
        };
        unless_gone(c, stop, || format!("stopping {}", want.container))?;
        // Its unnamed volumes are not left to the engine: it would take one that another container mounts by name.
        let remove = Op::ContainerRemove {
            container: id.clone(),
            force: true,
            volumes: false,
        };
        unless_gone(c, remove, || format!("removing {}", want.container))?;
    }
    for name in &found.owed.volumes {
        let op = Op::VolumeRemove { name: name.clone() };
        unless_gone(c, op, || format!("volume {name} was not removed"))?;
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

/// Asks for `op`; one with nothing left to do (already stopped, no such container or volume) is done.
fn unless_gone(c: &mut Client, op: Op, doing: impl Fn() -> String) -> Result<(), String> {
    match c.call(op) {
        Ok(_) => Ok(()),
        Err(f) if matches!(f.code, ErrorCode::Unchanged | ErrorCode::NotFound) => Ok(()),
        Err(f) => Err(said(&doing(), &f)),
    }
}

/// The sentence for a refusal, with the way on.
fn refused(c: &mut Client, refusal: &Refusal) -> String {
    match refusal {
        Refusal::NotOurs(name) => format!(
            "the container {name} was not made by this block: rename one of the two, or remove it with `doze containers rm {name}`"
        ),
        Refusal::InUse { volume, by } => {
            let name = match inspect(c, by) {
                Ok(Some(v)) => v.name,
                _ => by.chars().take(12).collect(),
            };
            format!(
                "the volume {volume} is mounted by the container {name} too: remove that one first (`doze containers rm {name}`)"
            )
        }
    }
}
