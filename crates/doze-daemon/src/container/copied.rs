//! What of a container block a backup copies, and what it leaves out: the block's named volumes, read from the engine by
//! the rules a reset goes by (`reset.rs`), so that what a restore replaces is only ever the block's own.

use super::ContainerPlanner;
use super::engine::{all_volumes, connect_within, inspect};
use super::request::{BLOCK_LABEL, STACK_LABEL, volume_of};
use super::reset::Found;
use crate::reset_note::Owed;
use doze_containers_proto::control::VolumeView;
use doze_control::{DataLeftOut, DataView, DataVolume};
use doze_order::Keyed;
use doze_runspec::Mount;

const NO_NAME: &str =
    "it has no name in doze.hcl: with a `volume` block for its path it is in the next backup";
const A_MOUNT: &str = "a folder of this machine: it is yours, and is left as it is";
const OLD_NAME: &str = "doze.hcl no longer names it";
const NONE: &str = "it has no volume: what it writes goes with it when it is made again";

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
        v.digest = there
            .map(|t| t.image_digest.to_string())
            .unwrap_or_default();
        let all = all_volumes(&mut c)?;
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
        v.left_out = self.left_out(&found);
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

    fn left_out(&self, found: &Found) -> Vec<DataLeftOut> {
        let left = |what: &str, why: &str| DataLeftOut {
            what: what.to_owned(),
            why: why.to_owned(),
        };
        let its = found.deletes.iter().chain(&found.leaves);
        let mut out: Vec<DataLeftOut> = its
            .filter(|i| !found.fresh.contains(&i.name) && !self.want.volumes.contains(&i.name))
            .filter_map(|i| match i.what.as_str() {
                "unnamed volume" => Some(left(&i.name, NO_NAME)),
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
        // Its volumes may be others now, and its container is made for those that were.
        *crate::lock(&self.ready) = None;
        self.held.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}
