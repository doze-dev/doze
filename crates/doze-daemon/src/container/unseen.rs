//! Which data a container loses sight of when it is made again from other settings: the one place that works it out, for
//! the question before a change, the refusal, the dry run and the sentence of `doze up`.
//!
//! A volume with a name is mounted by its name, wherever that is now. An unnamed one is taken over in its place
//! (`kept.rs`), so it is lost sight of when the block mounts something there itself.

use super::engine::{all_volumes, connect_within, inspect};
use super::kept::{is_free, unnamed};
use super::request::{Want, volume_of};
use doze_config::Unseen;
use doze_containers_proto::control::{ContainerView, VolumeView};
use doze_order::Order;
use doze_runspec::Mount;
use std::path::Path;
use std::time::Duration;

/// The volumes that the container of `want`'s name has now, and the one of `want` would not; `None` when
/// there is no container. It changes and wakes nothing.
///
/// # Errors
/// The engine does not say within `limit`.
pub(super) fn unseen(
    socket: &Path,
    want: &Want,
    limit: Duration,
) -> Result<Option<Vec<Unseen>>, String> {
    let mut c = connect_within(socket, limit)?;
    match inspect(&mut c, &want.container)? {
        Some(old) => Ok(Some(of(&old, &all_volumes(&mut c)?, want))),
        None => Ok(None),
    }
}

pub(super) fn of(old: &ContainerView, all: &[VolumeView], want: &Want) -> Vec<Unseen> {
    let mut out: Vec<Unseen> = old
        .request
        .mounts
        .iter()
        .filter_map(|m| one(m, all, want))
        .collect();
    out.order();
    out
}

fn one(m: &Mount, all: &[VolumeView], want: &Want) -> Option<Unseen> {
    let Mount::Volume {
        name: Some(volume),
        target,
        ..
    } = m
    else {
        return None;
    };
    let nobodys = unnamed(m, all);
    let there = all.iter().any(|v| v.name == *volume);
    let seen = match nobodys {
        true => is_free(m, want),
        false => want.volumes.contains(volume),
    };
    if !there || seen {
        return None;
    }
    let its = volume_of(&want.stack, &want.block, "");
    let name = volume.strip_prefix(&its).unwrap_or(volume);
    Some(Unseen {
        volume: volume.clone(),
        name: if nobodys {
            String::new()
        } else {
            name.to_owned()
        },
        path: target.clone(),
    })
}
