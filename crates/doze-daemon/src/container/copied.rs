//! What of a container block a backup copies, and what it leaves out: the block's named volumes, read from the engine by
//! the rules a reset goes by (`reset.rs`), so that what a restore replaces is only ever the block's own.

use super::engine::{all_volumes, connect_within, inspect};
use super::request::{BLOCK_LABEL, STACK_LABEL, Want, volume_of};
use super::reset::Found;
use super::unfinished::Copies;
use super::{ContainerPlanner, kept};
use crate::reset_note::Owed;
use doze_containers_proto::control::VolumeView;
use doze_control::{DataLeftOut, DataView, DataVolume};
use doze_order::{Distinct, Keyed};
use doze_runspec::Mount;
use std::collections::BTreeSet;

const NO_NAME: &str = "doze.hcl gives that volume no name. ";
const A_MOUNT: &str = "a folder of this machine: it is yours, and is left as it is";
const OLD_NAME: &str = "doze.hcl no longer names it";
const NONE: &str = "it has no volume: what it writes goes with it when it is made again";

/// An unnamed volume by where it is mounted, and how what is written there comes to be in a backup. A named one takes its
/// place: nothing is moved into it, and the unnamed one is kept beside it (`kept.rs`). `names` are those that the block has
/// or was told to take, and those of a volume that is there.
pub(super) fn no_name(
    volume: &str,
    unnamed: &[Mount],
    want: &Want,
    names: &mut BTreeSet<String>,
) -> DataLeftOut {
    let is = |m: &&Mount| kept::named(std::slice::from_ref(*m)).any(|n| n == volume);
    let (what, path) = match unnamed.iter().find(is) {
        Some(m) if !kept::is_free(m, want) => {
            let path = m.target();
            let what = format!("the unnamed volume that was at {path}");
            let why = format!(
                "the block has something else there now, and nothing uses the old volume. It is mounted again once doze.hcl has nothing at {path}; a reset of {} deletes it",
                want.block
            );
            return DataLeftOut { what, why };
        }
        Some(m) => (m.target().to_owned(), m.target()),
        None => {
            let short: String = volume.chars().take(12).collect();
            (format!("the unnamed volume {short}"), "its path")
        }
    };
    let mut all = std::iter::once("data".to_owned()).chain((2..).map(|n| format!("data-{n}")));
    let name = all.find(|n| !names.contains(n)).unwrap_or_default();
    let why = format!(
        "{NO_NAME}With `volume \"{name}\" {{ path = \"{path}\" }}` in the block, what is written there from then on is in every backup. That volume starts empty: what is there now stays in the old one, which doze keeps"
    );
    names.insert(name);
    DataLeftOut { what, why }
}

impl ContainerPlanner {
    /// What there is of its data now. It blocks, and wakes nothing.
    pub(crate) fn data(&self) -> DataView {
        let mut v = DataView {
            name: self.want.block.clone(),
            kind: "container".into(),
            image: self.want.image.clone(),
            container: self.want.container.clone(),
            folder: self.first.folder().to_string_lossy().into_owned(),
            ..DataView::default()
        };
        if let Err(why) = self.fill(&mut v) {
            v.refused = why;
        }
        v
    }

    fn fill(&self, v: &mut DataView) -> Result<(), String> {
        let found = self.reset_plan(&Owed::default(), true)?;
        let mut c = connect_within(&self.socket, self.says_within)?;
        let there = inspect(&mut c, &self.want.container)?;
        let all = all_volumes(&mut c)?;
        // With those of a container that went, whose next one is not made yet.
        let unnamed = kept::known(self.first.folder(), &self.want, there.as_ref(), &all)?;
        v.digest = there
            .map(|t| t.image_digest.to_string())
            .unwrap_or_default();
        let whose = found
            .leaves
            .iter()
            .find(|i| i.what == "volume" && self.want.volumes.contains(&i.name));
        if let Some(i) = whose {
            v.not_replaced = format!(
                "doze did not make its volume {} for this block ({}), so it does not replace what is in it",
                i.name, i.why
            );
        }
        v.volumes = self.its_volumes(&all, &found);
        let (does, said) = self.copies()?;
        v.sets_up = does == Copies::Waits;
        v.unfinished = said.map(|u| u.happened()).unwrap_or_default();
        v.left_out = self.left_out(&found, &unnamed, &all);
        Ok(())
    }

    fn its_volumes(&self, all: &[VolumeView], found: &Found) -> Vec<DataVolume> {
        let start = volume_of(&self.want.stack, &self.want.block, "");
        let named = self.want.request.mounts.iter().filter_map(|m| match m {
            Mount::Volume {
                name: Some(name),
                target,
                ..
            } => Some((name, target)),
            _ => None,
        });
        named
            .map(|(name, path)| {
                let is = all.iter().find(|v| v.name == *name);
                let new = || {
                    [
                        (STACK_LABEL.to_owned(), self.want.stack.clone()),
                        (BLOCK_LABEL.to_owned(), self.want.block.clone()),
                    ]
                    .into_iter()
                    .keyed()
                };
                DataVolume {
                    name: name.strip_prefix(&start).unwrap_or(name).to_owned(),
                    volume: name.clone(),
                    path: path.clone(),
                    // One that doze made a moment ago and nothing ran on is there with nothing in it.
                    there: is.is_some() && !found.fresh.contains(name),
                    bytes: is.map_or(0, |v| v.bytes),
                    labels: is.map_or_else(new, |v| v.labels.clone()),
                }
            })
            .collect()
    }

    /// `unnamed`: where each of its unnamed volumes is; `all`: every volume there is.
    fn left_out(&self, found: &Found, unnamed: &[Mount], all: &[VolumeView]) -> Vec<DataLeftOut> {
        let left = |what: &str, why: &str| DataLeftOut {
            what: what.to_owned(),
            why: why.to_owned(),
        };
        let start = volume_of(&self.want.stack, &self.want.block, "");
        let named = kept::named(&self.want.request.mounts);
        let named = named.map(|n| n.strip_prefix(&start).unwrap_or(n).to_owned());
        // One that is there from an earlier doze.hcl has something in it.
        let there = all.iter().filter_map(|v| v.name.strip_prefix(&start));
        let mut names: BTreeSet<String> = named.chain(there.map(str::to_owned)).distinct();
        let its = found.deletes.iter().chain(&found.leaves);
        let mut out: Vec<DataLeftOut> = its
            .filter(|i| !found.fresh.contains(&i.name) && !self.want.volumes.contains(&i.name))
            .filter_map(|i| match i.what.as_str() {
                "unnamed volume" => Some(no_name(&i.name, unnamed, &self.want, &mut names)),
                "volume" => Some(left(&i.name, OLD_NAME)),
                "folder" => Some(left(&i.name, A_MOUNT)),
                _ => None,
            })
            .collect();
        let any = |m: &Mount| matches!(m, Mount::Volume { .. });
        if out.is_empty() && !self.want.request.mounts.iter().any(any) {
            out.push(left(&self.want.block, NONE));
        }
        out
    }

    /// Nothing makes it, or its volumes, until [`ContainerPlanner::let_go`]: it blocks until one that is being made now is.
    pub(crate) fn hold(&self) {
        self.held.store(true, std::sync::atomic::Ordering::SeqCst);
        drop(crate::lock(&self.work));
    }

    pub(crate) fn let_go(&self) {
        // Its volumes may be others now, with data in them, and its container is made for those that were.
        self.forget();
        self.held.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}
