//! The container of a block created, on the block's own volumes.
//!
//! A volume that a container names and the engine does not have is made by the engine itself, without a word on whose it
//! is. So one that a person deletes after it was listed here, and before the container is created, comes back as
//! nobody's: a reset would leave it, with all that was written since, as "not made by doze". The volumes are looked at
//! again for that, before anything can have started on them: such a container is taken back, and created again.

use super::engine::{all_volumes, said};
use super::first_start::{FirstStart, VOLUME_LABEL, new_id};
use super::request::{BLOCK_LABEL, STACK_LABEL, Want};
use doze_containers_client::Client;
use doze_containers_proto::ErrorCode;
use doze_containers_proto::control::{Answer, ContainerView, Create, Op, Sleep, VolumeView};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

/// How often it is created before doze gives up on whoever deletes its volumes.
const TRIES: usize = 5;

type Labels = BTreeMap<String, String>;

/// The block's volumes as they were just before its container was created.
#[derive(Debug, Default)]
struct Volumes {
    /// Those made now, with their ids.
    made: BTreeMap<String, String>,
    /// What each one said of itself.
    labels: BTreeMap<String, Labels>,
}

/// Creates the container of `want`, published on `private`, and starts nothing. `first` notes what a volume made here is
/// first filled with, and `made` holds the volumes made here.
pub(super) fn create(
    c: &mut Client,
    want: &Want,
    private: Option<u16>,
    first: &FirstStart,
    made: &Mutex<BTreeSet<String>>,
) -> Result<ContainerView, String> {
    for _ in 0..TRIES {
        let its = volumes(c, want, made)?;
        first.begin(want, &its.made)?;
        let v = create_once(c, want, private)?;
        let now = all_volumes(c).inspect_err(|_| {
            // Not looked at, it would be taken for a good one the next time.
            let _ = remove(c, &v);
        })?;
        let lost = nobodys(&its, &now);
        if lost.is_empty() {
            return Ok(v);
        }
        remove(c, &v)?;
        for name in lost {
            remove_volume(c, name, &v, &now)?;
        }
    }
    Err(format!(
        "its volumes were deleted each time {} was created: something else on this machine deletes them",
        want.container
    ))
}

fn create_once(c: &mut Client, want: &Want, private: Option<u16>) -> Result<ContainerView, String> {
    let made = c
        .call(Op::ContainerCreate(Box::new(Create {
            name: Some(want.container.clone()),
            image: want.image.clone(),
            request: want.request(private),
            // doze's daemon decides when it sleeps (`container.sleep`); the engine never does on its own.
            sleep: Sleep::Never,
            stack: Some(want.stack.clone()),
            auto_remove: false,
        })))
        .map_err(|f| said("creating it", &f))?;
    match made {
        Answer::Container(v) => Ok(*v),
        _ => Err("the engine answered container.create with something else".into()),
    }
}

/// The volumes that said something of themselves before, and `now` say nothing: the engine made them again. One that a
/// person made without a word says nothing before and after.
fn nobodys<'a>(before: &'a Volumes, now: &[VolumeView]) -> Vec<&'a str> {
    let mute = |name: &str| now.iter().any(|v| v.name == name && v.labels.is_empty());
    let known = before.labels.iter().filter(|(_, l)| !l.is_empty());
    known
        .map(|(name, _)| name.as_str())
        .filter(|name| mute(name))
        .collect()
}

/// `v`, which never started, gone again.
fn remove(c: &mut Client, v: &ContainerView) -> Result<(), String> {
    let op = Op::ContainerRemove {
        container: v.id.clone(),
        force: true,
        volumes: false,
    };
    unless_gone(
        c,
        op,
        "removing the container made on volumes that are gone",
    )
}

/// The volume `name`, which the engine made for `v` and nothing ever wrote to. One that another container mounts too is
/// left, and said.
fn remove_volume(
    c: &mut Client,
    name: &str,
    v: &ContainerView,
    now: &[VolumeView],
) -> Result<(), String> {
    let others = |vol: &VolumeView| vol.name == name && vol.used_by.iter().any(|by| *by != v.id);
    if now.iter().any(others) {
        return Err(format!(
            "the volume {name} was deleted and made again for another container, so it is not known whose it is"
        ));
    }
    let op = Op::VolumeRemove {
        name: name.to_owned(),
    };
    unless_gone(c, op, &format!("removing the empty volume {name}"))
}

fn unless_gone(c: &mut Client, op: Op, what: &str) -> Result<(), String> {
    match c.call(op) {
        Err(f) if f.code != ErrorCode::NotFound => Err(said(what, &f)),
        _ => Ok(()),
    }
}

/// Its volumes, made when missing, labelled with the stack and the block, which say that they are this block's to delete
/// (`reset.rs`), and with an id. Each is in `made` from before the engine has it, so that
/// one who looks meanwhile knows it to be new.
fn volumes(c: &mut Client, want: &Want, made: &Mutex<BTreeSet<String>>) -> Result<Volumes, String> {
    let mut its = Volumes::default();
    if want.volumes.is_empty() {
        return Ok(its);
    }
    let have = all_volumes(c)?;
    for name in &want.volumes {
        if let Some(v) = have.iter().find(|v| &v.name == name) {
            its.labels.insert(name.clone(), v.labels.clone());
            continue;
        }
        let id = new_id()?;
        let labels = BTreeMap::from([
            (STACK_LABEL.to_owned(), want.stack.clone()),
            (BLOCK_LABEL.to_owned(), want.block.clone()),
            (VOLUME_LABEL.to_owned(), id.clone()),
        ]);
        crate::lock(made).insert(name.clone());
        let Err(f) = c.call(Op::VolumeCreate {
            name: name.clone(),
            labels: labels.clone(),
        }) else {
            its.made.insert(name.clone(), id);
            its.labels.insert(name.clone(), labels);
            continue;
        };
        crate::lock(made).remove(name);
        if f.code != ErrorCode::Conflict {
            return Err(said(&format!("creating volume {name}"), &f));
        }
    }
    Ok(its)
}

#[cfg(test)]
#[path = "create_tests.rs"]
mod tests;
