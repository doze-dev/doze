//! The container of a block created, on the block's own volumes, in place of the one made from an older block.
//!
//! The old one goes only when all that can fail before has not: the image is there, and so are the volumes.
//!
//! A volume that a container names and the engine does not have is made by the engine itself, without a word on whose it
//! is. So one that somebody deletes after it was listed here, and before the container is created, comes back as
//! nobody's, and a reset would leave it, with all that was written since. The volumes are looked at once more for that,
//! before anything can have started on them. Such a container is taken back, and the block does not start. The volume is
//! left: whether the engine made it, or somebody who puts their data back, cannot be told.

use super::engine::{all_volumes, free_port, said, stop_old};
use super::first_start::{FirstStart, VOLUME_LABEL, new_id};
use super::image::AnyDoes;
use super::made_for::Elses;
use super::request::{BLOCK_LABEL, KEPT_LABEL, Private, STACK_LABEL, Want};
use super::{Volumes, kept, last};
use doze_containers_client::Client;
use doze_containers_proto::ErrorCode;
use doze_containers_proto::control::{Answer, ContainerView, Create, Op, Sleep};
use doze_runspec::Mount;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// What each volume of the block says of itself.
type Labels = BTreeMap<String, BTreeMap<String, String>>;

/// Creates the container of `want` in place of `old`, and starts nothing; its id, and where its ports are published. `first`
/// notes what a volume made here is first filled with, `noted` what became of the volumes, and `any` whether an image for
/// another platform does.
pub(super) fn create(
    c: &mut Client,
    want: &Want,
    old: Option<ContainerView>,
    first: &FirstStart,
    (noted, any): (&Mutex<Volumes>, &AnyDoes),
) -> Result<(String, Private), String> {
    let notes = first.folder();
    let private = free_ports(want)?;
    let mut its = volumes(c, want, first, noted)?;
    let known = match &old {
        None => left(c, want, first)?,
        old => kept::known(notes, want, old.as_ref(), &all_volumes(c)?)?,
    };
    if let Some(old) = old {
        kept::write(notes, &want.container, &known, &[])?;
        stop_old(c, old.id)?;
        // Its stop may have taken a while.
        its = volumes(c, want, first, noted)?;
    }
    let (kept, set_aside) = kept::taken(known, want);
    let v = create_once(c, want, &private, &kept)?;
    let right = super::image::made_right(c, want, &v, any).inspect_err(|_| {
        // Not looked at, it would be taken for a good one the next time.
        let _ = take_back(c, &v);
    })?;
    if !right {
        take_back(c, &v)?;
        return Err(format!(
            "{} was pulled for another platform while the container was made; start again",
            want.image
        ));
    }
    let lost = lost(c, want, &its, &kept).inspect_err(|_| {
        // Not looked at, it would be taken for a good one the next time.
        let _ = take_back(c, &v);
    })?;
    if let Some(lost) = lost {
        // Noted first: with the container still there, it would start on it the next time.
        if let Lost::Named(name) = lost {
            crate::lock(noted).nobodys(name);
        }
        take_back(c, &v)?;
        return Err(match lost {
            Lost::ToAnother(name, who) => who.refusal("volume", name),
            Lost::Named(name) => not_known(name),
            Lost::Unnamed(name) => format!(
                "its unnamed volume {name} was deleted while the container was made again, and there is another of that name now. Nothing was started on it, and doze does not delete it. Start again: the container then begins with a new, empty volume"
            ),
        });
    }
    last::note(notes, want, &v, &kept);
    unnamed(want, &v, first)?;
    kept::write(notes, &want.container, &set_aside, &kept)?;
    Ok((v.id, private))
}

/// Notes the unnamed volumes that the engine made for the container `v`: those it did not take over (`kept.rs`). One that
/// has run may have written to them, and nothing new is known of them.
pub(super) fn unnamed(want: &Want, v: &ContainerView, first: &FirstStart) -> Result<(), String> {
    if v.started_ms.is_some() {
        return Ok(());
    }
    let over = v.request.labels.get(KEPT_LABEL).map(String::as_str);
    let over: Vec<&str> = over.unwrap_or_default().split(',').collect();
    let new = kept::named(&v.request.mounts)
        .filter(|n| !over.contains(n) && !want.volumes.iter().any(|w| w == n));
    first.unnamed(&new.map(str::to_owned).collect::<Vec<_>>())
}

/// The unnamed volumes for a container that has none before it to say which they are.
///
/// # Errors
/// Its data is gone, or it is not clear where it is: an empty volume in its place would hide that.
fn left(c: &mut Client, want: &Want, first: &FirstStart) -> Result<Vec<Mount>, String> {
    let all = all_volumes(c)?;
    let left = last::left(first, want, &all, kept::noted(first.folder(), want, &all)?)?;
    if let Some(unclear) = &left.unclear {
        return Err(last::which(want, unclear));
    }
    if !left.gone.is_empty() {
        let gone: Vec<String> = kept::named(&left.gone).map(str::to_owned).collect();
        return Err(last::missing(want, &gone));
    }
    for m in &left.there {
        crate::say::say(format_args!(
            "container {}: its container was gone, and it is made again on the volume it had at {}",
            want.block,
            m.target()
        ));
    }
    Ok(left.there)
}

/// Why nothing starts on a volume that lost its word on whose it is, for as long as `noted` has it and it says nothing.
pub(super) fn refused(
    c: &mut Client,
    first: &FirstStart,
    noted: &Mutex<Volumes>,
) -> Result<(), String> {
    let nobodys = crate::lock(noted).nobodys.clone();
    if nobodys.is_empty() {
        return Ok(());
    }
    let all = all_volumes(c)?;
    let still = |n: &&String| all.iter().any(|v| v.name == **n && v.labels.is_empty());
    match nobodys.iter().find(still) {
        Some(name) => Err(not_known(name)),
        None => {
            // A person was told that it was gone, and to delete the one in its place: its data is not to be asked about again.
            first.forget(&nobodys)?;
            crate::lock(noted).nobodys.clear();
            Ok(())
        }
    }
}

fn not_known(name: &str) -> String {
    format!(
        "its volume {name} was deleted while the container was made, and there is one of that name now that does not say whose it is. Nothing was started on it, and doze does not delete it. If nobody put data in it, delete it (`docker volume rm {name}`) and start again. If it holds data you put there, stop doze and start it again: it then uses the volume as it is"
    )
}

/// A free port for each that `want` publishes.
fn free_ports(want: &Want) -> Result<Private, String> {
    let main = want.port.map(|_| free_port()).transpose()?;
    let mut private = Private {
        main,
        ..Private::default()
    };
    for b in &want.beside {
        private.beside.insert(b.name.clone(), free_port()?);
    }
    Ok(private)
}

fn create_once(
    c: &mut Client,
    want: &Want,
    private: &Private,
    kept: &[Mount],
) -> Result<ContainerView, String> {
    let made = c
        .call(Op::ContainerCreate(Box::new(Create {
            name: Some(want.container.clone()),
            image: want.image.clone(),
            request: want.request(private, kept),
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

/// A volume that is not the one it was before the container was created.
enum Lost<'a> {
    Named(&'a str),
    Unnamed(&'a str),
    /// Another block's now.
    ToAnother(&'a str, Elses),
}

/// The volume that said something of itself `before`, and says nothing now or is another block's, or the one of `kept` that is no unnamed one now.
/// One that a person made without a word, before doze came, says nothing before and after.
fn lost<'a>(
    c: &mut Client,
    want: &Want,
    before: &'a Labels,
    kept: &'a [Mount],
) -> Result<Option<Lost<'a>>, String> {
    if before.is_empty() && kept.is_empty() {
        return Ok(None);
    }
    let now = all_volumes(c)?;
    let mute = |name: &str| now.iter().any(|v| v.name == name && v.labels.is_empty());
    let mut known = before.iter().filter(|(_, l)| !l.is_empty());
    if let Some((name, _)) = known.find(|(n, _)| mute(n)) {
        return Ok(Some(Lost::Named(name)));
    }
    for name in before.keys() {
        let now = now.iter().find(|v| v.name == *name);
        if let Some(who) = now.and_then(|v| want.elses(&v.labels)) {
            return Ok(Some(Lost::ToAnother(name, who)));
        }
    }
    let there = |name: &str| now.iter().any(|v| v.name == name && v.anonymous);
    Ok(kept::named(kept).find(|n| !there(n)).map(Lost::Unnamed))
}

/// `v` gone again, unless somebody started it meanwhile: what runs is not removed.
fn take_back(c: &mut Client, v: &ContainerView) -> Result<(), String> {
    let op = Op::ContainerRemove {
        container: v.id.clone(),
        force: false,
        volumes: false,
    };
    match c.call(op) {
        Err(f) if f.code != ErrorCode::NotFound => {
            Err(said("removing the container just made", &f))
        }
        _ => Ok(()),
    }
}

/// Its volumes, made when missing, labelled with the stack and the block, which say that they are this block's to delete
/// (`reset.rs`), and with an id; what each says of itself. Each one made here is in `noted` from before the engine has
/// it, so that one who looks meanwhile knows it to be new.
pub(super) fn volumes(
    c: &mut Client,
    want: &Want,
    first: &FirstStart,
    noted: &Mutex<Volumes>,
) -> Result<Labels, String> {
    let have = match want.volumes.is_empty() {
        true => Vec::new(),
        false => all_volumes(c)?,
    };
    let mut its = Labels::new();
    let mut missing = BTreeMap::new();
    for name in &want.volumes {
        match have.iter().find(|v| &v.name == name) {
            Some(v) => {
                its.insert(name.clone(), v.labels.clone());
            }
            None => {
                missing.insert(name.clone(), new_id()?);
            }
        }
    }
    let gone = first.held(want, missing.keys())?;
    if !gone.is_empty() {
        return Err(last::missing(want, &gone));
    }
    // Before they are made: the container is created right after.
    first.begin(want, &missing)?;
    for (name, id) in missing {
        let labels = BTreeMap::from([
            (STACK_LABEL.to_owned(), want.stack.clone()),
            (BLOCK_LABEL.to_owned(), want.block.clone()),
            (VOLUME_LABEL.to_owned(), id),
        ]);
        crate::lock(noted).made.insert(name.clone());
        let op = Op::VolumeCreate {
            name: name.clone(),
            labels: labels.clone(),
        };
        if let Err(f) = c.call(op) {
            crate::lock(noted).made.remove(&name);
            if f.code != ErrorCode::Conflict {
                return Err(said(&format!("creating volume {name}"), &f));
            }
        }
        its.insert(name, labels);
    }
    Ok(its)
}

#[cfg(test)]
#[path = "create_tests.rs"]
mod tests;
