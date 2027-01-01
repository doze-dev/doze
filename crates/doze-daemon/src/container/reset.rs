//! What a reset of a container block deletes, and what it leaves. A block owns its container, the volumes doze made for
//! it and the unnamed volumes the engine made for its container; everything else it uses is left and said:
//!
//! | What the block uses                                     | A reset                                     |
//! |---------------------------------------------------------|---------------------------------------------|
//! | its container (this stack's and this block's labels)    | removed                                     |
//! | a volume labelled with this stack and this block        | removed                                     |
//! | one so labelled that doze.hcl no longer names           | removed, and said to be so                  |
//! | a volume labelled with this stack and no block          | removed, unless another block names it too  |
//! | an unnamed volume of its container (an image's `VOLUME`)| removed, unless another container mounts it |
//! | one labelled with this stack alone that no block names   | left: its name is no proof, and it is said  |
//! | a volume with no stack label                            | left                                        |
//! | a folder of this machine (`mount`)                      | left                                        |
//! | its own volume, mounted by another container            | the reset is refused: nothing is removed    |
//! | a container of its name that another block, or no block, made | the reset is refused: nothing is removed    |
//! | a volume the block names that another stack or block made | the same; a reset taken up again leaves it |
//! | all of it, with another project folder (`namesake.rs`)   | the reset is refused: nothing is removed    |
//!
//! A volume's labels are written once, when it is made, so they say who made it; a name alone proves nothing (anyone
//! can make a volume called `shop-db-data`). One made before volumes were labelled with their block carries the stack
//! alone; its name says the block, except where two blocks of the stack spell the same one (`a-b` with `c`, `a` with
//! `b-c`), and then it is left.
//!
//! A reset cut short may be finished after the stack was renamed ([`sort_owed`]). Only what its record names goes, judged
//! by the stack name it was made under, which the record holds; what is there still and is not the block's to delete is
//! left, and said. What the block has under its new name is none of that reset's.

use super::made_for::{Elses, Made};
use super::request::{BLOCK_LABEL, KEPT_LABEL, STACK_LABEL, Want};
use crate::reset_note::Owed;
use doze_containers_proto::control::{ContainerPhase, ContainerView, VolumeView};
use doze_control::{ResetItemView, ResetView};
use doze_runspec::Mount;
use std::collections::{BTreeMap, BTreeSet};

/// What the engine has that a reset, or a start, looks at.
#[derive(Debug, Clone, Default)]
pub(crate) struct Has {
    /// The container of the block's name, and those an earlier reset still owes.
    pub(super) containers: Vec<ContainerView>,
    /// Every volume.
    pub(super) volumes: Vec<VolumeView>,
}

impl Has {
    pub(super) fn is_empty(&self) -> bool {
        self.containers.is_empty() && self.volumes.is_empty()
    }
}

/// What the engine has of a block's, sorted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// The containers that go: id and name.
    pub(super) containers: Vec<(String, String)>,
    pub(crate) deletes: Vec<ResetItemView>,
    pub(crate) leaves: Vec<ResetItemView>,
    /// The same as a record holds it.
    pub(crate) owed: Owed,
    /// Of what goes, what was made since doze started and never ran ([`never_ran`]): on no list, and no loss.
    pub(crate) fresh: Vec<String>,
    /// It starts empty: nothing it writes to is left, where its old data could be.
    pub(crate) empty: bool,
}

/// A reset that did not finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NotReset {
    pub(crate) why: String,
    /// Something may be deleted already: what is left is not data to start on.
    pub(crate) begun: bool,
}

impl NotReset {
    /// Before anything was deleted.
    pub(crate) fn before(why: String) -> NotReset {
        NotReset { why, begun: false }
    }

    /// Once deleting had begun.
    pub(crate) fn midway(why: String) -> NotReset {
        NotReset { why, begun: true }
    }
}

impl super::ContainerPlanner {
    /// While a reset of the block is not finished, or somebody copies its data: why nothing starts, and the way on.
    pub(super) fn half_reset(&self) -> Option<String> {
        if self.held.load(std::sync::atomic::Ordering::SeqCst) {
            return Some("its data is being copied or replaced right now".into());
        }
        self.place
            .barred(&self.want.block, Some(&self.want.container))
    }

    pub(crate) fn place(&self) -> &crate::reset_note::Place {
        &self.place
    }
}

/// What a reset of an instance that was a container, and is something else now, did: its `folder` went, and what is
/// `owed` of the container is left, for the engine is asked only about a container's block.
pub(crate) fn was_container(owed: &Owed, folder: Option<ResetItemView>) -> ResetView {
    let left = |what: &'static str| {
        move |name: &String| {
            ResetItemView::new(what, name)
                .because("of the container it was: doze deletes it when it is one again")
        }
    };
    let containers = owed.containers.iter().map(left("container"));
    ResetView {
        deletes: folder.into_iter().collect(),
        leaves: containers
            .chain(owed.volumes.iter().map(left("volume")))
            .collect(),
        empty: true,
        ..ResetView::default()
    }
}

/// Said while one of doze's own has a block's volumes open, for whoever cannot say who that works for (`crate::data`).
pub(crate) const AT_WORK: &str =
    "a `doze backup` or a `doze restore` is at its data: try again when that is done";

/// Said when doze's own look at the data ([`doze_backup::LOOKS`]) takes too long to wait for.
pub(super) const LOOKS_AT_IT: &str = "doze is looking at its data: try again in a moment";

/// Why nothing is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Refusal {
    /// The container of its name does not say that this block made it.
    NotOurs(String),
    /// It was made by another block, of this stack or another.
    Elses(Elses),
    /// Its volume is mounted by another container (its id) too.
    InUse { volume: String, by: String },
}

/// Who made a volume the block names.
enum Maker {
    ThisBlock,
    Other(String),
}

/// Sorts what the engine has; `owed`: what an earlier reset that was cut short still has to remove, and what a person
/// agreed to lose.
pub(super) fn sort(want: &Want, has: &Has, owed: &Owed) -> Result<Found, Refusal> {
    let mut s = Sorting {
        want,
        has,
        owed,
        out: Found {
            owed: Owed {
                folders: owed.folders.clone(),
                ..Owed::default()
            },
            ..Found::default()
        },
    };
    s.stacks();
    s.containers()?;
    let mut writes_to_left = s.its_volumes()?;
    s.volumes_no_longer_named()?;
    s.unnamed_volumes()?;
    for m in &want.request.mounts {
        if let Mount::Bind {
            source, read_only, ..
        } = m
        {
            writes_to_left |= !read_only;
            s.leave("folder", source, "a folder of this machine");
        }
    }
    // With nowhere else to write, what it wrote was in the container itself, which goes.
    s.out.empty = !writes_to_left;
    s.out.owed.empty = s.out.empty;
    Ok(s.out)
}

/// The same of what a reset still `owed` when the stack had another name, and of nothing else the block has.
pub(super) fn sort_owed(want: &Want, has: &Has, owed: &Owed) -> Result<Found, Refusal> {
    let mut s = Sorting {
        want,
        has,
        owed,
        out: Found::default(),
    };
    for c in &has.containers {
        match s.owed_to(&c.request.labels, &c.name) {
            Ok(()) => s.goes(c),
            Err(why) => s.leave("container", &c.name, why),
        }
    }
    let named = |v: &&VolumeView| !v.anonymous && owed.volumes.contains(&v.name);
    for v in has.volumes.iter().filter(named) {
        s.owed_volume(v, "")?;
    }
    s.unnamed_volumes()?;
    Ok(s.out)
}

struct Sorting<'a> {
    want: &'a Want,
    has: &'a Has,
    owed: &'a Owed,
    out: Found,
}

impl Sorting<'_> {
    fn leave(&mut self, what: &str, name: &str, why: impl Into<String>) {
        self.out
            .leaves
            .push(ResetItemView::new(what, name).because(why));
    }

    /// The stack names the record goes on by: this one's, and those of an earlier reset.
    fn stacks(&mut self) {
        let mut all = vec![self.want.stack.clone()];
        all.extend(self.owed.stacks.iter().cloned());
        let mut seen = BTreeSet::new();
        all.retain(|s| seen.insert(s.clone()));
        self.out.owed.stacks = all;
    }

    /// The block's container, and one an earlier reset owes under the name it had.
    fn containers(&mut self) -> Result<(), Refusal> {
        for c in &self.has.containers {
            let ours = self.want.made(&c.request.labels) == Made::Here;
            if c.name == self.want.container && !ours {
                let who = self.want.container_elses(&c.request.labels);
                return Err(who.map_or_else(|| Refusal::NotOurs(c.name.clone()), Refusal::Elses));
            }
            if !ours && let Err(why) = self.owed_to(&c.request.labels, &c.name) {
                self.leave("container", &c.name, why);
                continue;
            }
            self.goes(c);
        }
        Ok(())
    }

    fn goes(&mut self, c: &ContainerView) {
        self.out.containers.push((c.id.clone(), c.name.clone()));
        let item = ResetItemView::new("container", &c.name);
        self.out.deletes.push(item);
        self.out.owed.containers.push(c.name.clone());
    }

    /// The volumes the block names. `true`: one it writes to is left.
    fn its_volumes(&mut self) -> Result<bool, Refusal> {
        let mut writes_to_left = false;
        for name in &self.want.volumes {
            let Some(v) = self.has.volumes.iter().find(|v| &v.name == name) else {
                // Not made yet, or removed by a reset cut short: the next start makes it, empty.
                continue;
            };
            match maker(v, self.want) {
                Maker::ThisBlock => self.take(v, "")?,
                Maker::Other(why) => {
                    writes_to_left |= writable(self.want, name);
                    self.leave("volume", name, why);
                }
            }
        }
        Ok(writes_to_left)
    }

    /// Its data under a name it had before: left alone it would come back, with the old rows, when the name does. One
    /// that is not proven to be the block's is left, and never in silence.
    fn volumes_no_longer_named(&mut self) -> Result<(), Refusal> {
        let has = self.has;
        let unlisted = |v: &&VolumeView| !v.anonymous && !self.want.volumes.contains(&v.name);
        for v in has.volumes.iter().filter(unlisted).collect::<Vec<_>>() {
            if self.want.made(&v.labels) == Made::Here {
                self.take(v, "doze.hcl no longer names it")?;
            } else if self.owed.volumes.contains(&v.name) {
                self.owed_volume(v, "it is of a reset that was not finished")?;
            } else if self.may_be_its(v) {
                self.leave(
                    "volume",
                    &v.name,
                    "it does not say which block it was made for, and doze.hcl names it nowhere",
                );
            }
        }
        Ok(())
    }

    /// `v`, which an earlier reset owes; `why`: what to say of it when it goes.
    fn owed_volume(&mut self, v: &VolumeView, why: &str) -> Result<(), Refusal> {
        match self.owed_to(&v.labels, &v.name) {
            Ok(()) => self.take(v, why)?,
            Err(why) => self.leave("volume", &v.name, why),
        }
        Ok(())
    }

    /// Named as the block's are, by an older doze that wrote only the stack on a volume.
    fn may_be_its(&self, v: &VolumeView) -> bool {
        let start = super::request::volume_of(&self.want.stack, &self.want.block, "");
        self.want.made(&v.labels) == Made::Stack
            && !self.want.others.contains_key(&v.name)
            && v.name.starts_with(&start)
    }

    /// Something an earlier reset owes under `name` is this block's still, going by the stack names it was made under;
    /// `Err`: why not.
    fn owed_to(&self, labels: &BTreeMap<String, String>, name: &str) -> Result<(), String> {
        let Some(stack) = labels.get(STACK_LABEL) else {
            return Err("it does not say that doze made it".into());
        };
        if !self.owed.stacks.contains(stack) {
            return Err(format!("the stack {stack} made it"));
        }
        match (labels.get(BLOCK_LABEL), self.want.others.get(name)) {
            (Some(b), _) if *b != self.want.block => Err(format!("made for {b}")),
            (None, Some(other)) => Err(format!("{other} names it too")),
            _ => Ok(()),
        }
    }

    fn unnamed_volumes(&mut self) -> Result<(), Refusal> {
        for v in &self.has.volumes {
            if !self.unnamed_of(v) {
                continue;
            }
            if self.other_user(v).is_some() {
                self.leave("unnamed volume", &v.name, "another container mounts it");
            } else {
                self.take(v, "")?;
            }
        }
        Ok(())
    }

    /// `v` is deleted, unless another container mounts it. `why`: what to say of one the block does not name.
    fn take(&mut self, v: &VolumeView, why: &str) -> Result<(), Refusal> {
        if let Some(by) = self.other_user(v) {
            return Err(Refusal::InUse {
                volume: v.name.clone(),
                by: by.to_owned(),
            });
        }
        let what = if v.anonymous {
            "unnamed volume"
        } else {
            "volume"
        };
        self.out.deletes.push(ResetItemView {
            bytes: i64::try_from(v.bytes).unwrap_or(i64::MAX),
            why: why.to_owned(),
            ..ResetItemView::new(what, &v.name)
        });
        self.out.owed.volumes.push(v.name.clone());
        Ok(())
    }

    /// A container that mounts `v` and does not go.
    fn other_user<'v>(&self, v: &'v VolumeView) -> Option<&'v str> {
        let goes = |u: &str| {
            let all = &self.out.containers;
            all.iter().any(|(id, name)| id == u || name == u)
        };
        v.used_by.iter().map(String::as_str).find(|u| !goes(u))
    }

    /// `v` is an unnamed volume of a container that goes, or was when a reset that was cut short began, or when a person
    /// was asked.
    fn unnamed_of(&self, v: &VolumeView) -> bool {
        let goes = |c: &ContainerView| self.out.containers.iter().any(|(id, _)| *id == c.id);
        let mut its = self.has.containers.iter().filter(|c| goes(c));
        let said = self.want.made(&v.labels) == Made::Here;
        v.anonymous && (said || its.any(|c| mounts(c, v)) || self.owed.volumes.contains(&v.name))
    }
}

fn mounts(c: &ContainerView, v: &VolumeView) -> bool {
    v.used_by.contains(&c.id)
        || c.request
            .mounts
            .iter()
            .any(|m| matches!(m, Mount::Volume { name: Some(n), .. } if *n == v.name))
}

/// Of what the engine has, what was made and never ran, so that nobody's data is in it: the block's container while it
/// was never started, with its unnamed volumes, and the volumes this daemon made for it (`made`), which are empty until
/// then. A volume that was there before is not among them, whoever's container mounts it now. `making`: the container
/// is still to be made; one that was made and is not there any more may have run.
pub(super) fn never_ran(
    want: &Want,
    has: &Has,
    made: &BTreeSet<String>,
    making: bool,
) -> Vec<String> {
    match has.containers.iter().find(|c| c.name == want.container) {
        None if making => made.iter().cloned().collect(),
        Some(c) if c.phase == ContainerPhase::Created && c.started_ms.is_none() => {
            let kept = c.request.labels.get(KEPT_LABEL);
            let kept: Vec<&str> = kept.map_or(Vec::new(), |all| all.split(',').collect());
            // What the container before it wrote is in those it took over.
            let new = |v: &&VolumeView| v.anonymous && !kept.contains(&v.name.as_str());
            let its = has.volumes.iter().filter(new).filter(|v| mounts(c, v));
            let unnamed = its.map(|v| v.name.clone());
            let named = made.iter().cloned();
            [c.name.clone()]
                .into_iter()
                .chain(unnamed)
                .chain(named)
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Who made `v`, by its labels (the module doc's table).
fn maker(v: &VolumeView, want: &Want) -> Maker {
    match (want.made(&v.labels), want.others.get(&v.name)) {
        (Made::Unsaid, _) => Maker::Other("it does not say that doze made it".into()),
        (Made::Elses(Elses::Stack(s, _)), _) => Maker::Other(format!("the stack {s} made it")),
        (Made::Elses(Elses::Block(b)), _) => Maker::Other(format!("made for {b}")),
        (Made::Stack, Some(rival)) => Maker::Other(format!("{rival} names it too")),
        _ => Maker::ThisBlock,
    }
}

/// The block mounts the volume `name` to write to it.
fn writable(want: &Want, name: &str) -> bool {
    want.request.mounts.iter().any(
        |m| matches!(m, Mount::Volume { name: Some(n), read_only, .. } if n == name && !read_only),
    )
}

#[cfg(test)]
mod tests;
