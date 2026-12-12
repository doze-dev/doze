//! The engine's events folded into what a client keeps of it: the engine's view, its containers, its notices and
//! its stock (images, volumes, the disk and what a clean-up would remove). One fold for every surface that follows
//! the engine (the app's hub, the terminal UI): each lends the places it keeps these in ([`Fold`]) and keeps only
//! its own screen's state beside them, so a new event or rule is folded once.
//!
//! A surface reads the lists whole only on a new connection, from `engine.status`'s `seq` on, and from then on only
//! folds: every writer of the stock is told by the engine (`events_and_stock`).

use doze_containers_proto::control::{
    ContainerView, DiskReclaimView, DiskView, EngineView, EventKind, ImageView, NeedsYouView,
    VolumeView,
};

/// The places a surface keeps what the engine said.
#[derive(Debug)]
pub struct Fold<'a> {
    /// The engine's view.
    pub engine: &'a mut Option<EngineView>,
    /// Every container.
    pub containers: &'a mut Vec<ContainerView>,
    /// Every image.
    pub images: &'a mut Vec<ImageView>,
    /// Every volume.
    pub volumes: &'a mut Vec<VolumeView>,
    /// What the engine holds on disk.
    pub disk: &'a mut Option<DiskView>,
    /// What a clean-up with volumes would remove (the engine's dry run; its images alone are one without).
    pub reclaimable: &'a mut Option<DiskReclaimView>,
    /// Where the notices that stand are kept; `None`: in the engine's view (`needs_you`).
    pub notices: Option<&'a mut Vec<NeedsYouView>>,
}

/// Puts `item` where `same` finds it, or at the end. Whether anything changed.
fn put<T: PartialEq + Clone>(list: &mut Vec<T>, item: &T, same: impl Fn(&T) -> bool) -> bool {
    match list.iter_mut().find(|x| same(x)) {
        Some(slot) if slot == item => false,
        Some(slot) => {
            *slot = item.clone();
            true
        }
        None => {
            list.push(item.clone());
            true
        }
    }
}

/// Takes out what `gone` finds. Whether anything went.
fn drop_where<T>(list: &mut Vec<T>, gone: impl Fn(&T) -> bool) -> bool {
    let before = list.len();
    list.retain(|x| !gone(x));
    before != list.len()
}

impl Fold<'_> {
    /// Folds one event in, and says whether anything kept here changed. A pull's steps, wakes, meters and an exec's
    /// end are each surface's own to keep, and change nothing here.
    pub fn apply(self, kind: &EventKind) -> bool {
        match kind {
            EventKind::Engine(v) => {
                let changed = self.engine.as_ref() != Some(v);
                *self.engine = Some(v.clone());
                changed
            }
            EventKind::Container(c) => put(self.containers, c, |x| x.id == c.id),
            EventKind::ContainerRemoved { id } => drop_where(self.containers, |c| c.id == *id),
            EventKind::Image(i) => put(self.images, i, |x| x.digest == i.digest),
            EventKind::ImageRemoved { digest } => drop_where(self.images, |i| i.digest == *digest),
            EventKind::Volume(v) => put(self.volumes, v, |x| x.name == v.name),
            EventKind::VolumeRemoved { name } => drop_where(self.volumes, |v| v.name == *name),
            EventKind::Disk { disk, reclaimable } => {
                let changed =
                    *self.disk != Some(*disk) || self.reclaimable.as_ref() != Some(reclaimable);
                *self.disk = Some(*disk);
                *self.reclaimable = Some(reclaimable.clone());
                changed
            }
            EventKind::NeedsYou(n) => {
                let notices = match self.notices {
                    Some(kept) => kept,
                    None => match self.engine.as_mut() {
                        Some(e) => &mut e.needs_you,
                        None => return false,
                    },
                };
                let before = notices.clone();
                crate::needs::apply(notices, n.clone());
                before != *notices
            }
            EventKind::Pull(_)
            | EventKind::Wake { .. }
            | EventKind::Stats(_)
            | EventKind::ExecExited { .. }
            | EventKind::Unknown => false,
        }
    }
}

/// What a clean-up without volumes would remove: the images of the engine's dry run, with their bytes alone.
#[must_use]
pub fn images_only(reclaimable: &DiskReclaimView) -> DiskReclaimView {
    DiskReclaimView {
        dry_run: reclaimable.dry_run,
        images: reclaimable.images.clone(),
        volumes: Vec::new(),
        bytes: reclaimable.images.iter().map(|i| i.bytes).sum(),
    }
}

#[cfg(test)]
#[path = "fold_tests.rs"]
mod tests;
