//! The engine as a client follows it: one model, folded once, for every surface that follows the engine (the app's
//! hub, the terminal UI). A surface reads the engine whole once ([`Snapshot::read`], [`EngineModel::load`]), then
//! folds each event of `events_and_stock` from the snapshot's `seq` on ([`EngineModel::apply`]); on a new
//! connection it resumes from [`EngineModel::next`] and reads whole again only when the engine no longer holds that
//! far back (`doze_containers_client::Client::follow`). Each surface keeps its own screen's state beside the
//! model (a selection, a toast, a chart's history) and never writes into it, so a new event or rule is folded here
//! once and every surface says the same engine.

use crate::{Container, Told};
use doze_containers_proto::control::{
    Answer, ContainerView, DiskReclaimView, DiskView, EngineView, Event, EventKind, ImageView,
    NeedsYouView, Op, PullProgress, StatsView, VmPhase, VolumeView,
};
use doze_containers_proto::{ErrorCode, Fault};

use crate::needs;
use crate::pull::Pull;

/// What the engine keeps, read whole on a new connection: none of it wakes anything.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// `engine.status`, read first: its `seq` is where the events follow from.
    pub engine: EngineView,
    /// `container.list`.
    pub containers: Vec<ContainerView>,
    /// `image.list`.
    pub images: Vec<ImageView>,
    /// `volume.list`.
    pub volumes: Vec<VolumeView>,
    /// `disk.usage`, when it answered.
    pub disk: Option<DiskView>,
    /// `disk.reclaim` as a dry run with volumes, when it answered (its images alone are the clean-up without them).
    pub reclaimable: Option<DiskReclaimView>,
}

impl Snapshot {
    /// Reads it through `call` (one connection's unary requests): the engine's view first, so that the events
    /// asked for from its `seq` tell everything that changed while the lists were read. The engine and its lists
    /// must answer; the disk's two figures may not (an engine whose disk cannot be measured still shows its
    /// containers).
    ///
    /// # Errors
    /// The engine's fault for `engine.status` or a list, or `internal` when it answers something else.
    pub fn read(mut call: impl FnMut(Op) -> Result<Answer, Fault>) -> Result<Snapshot, Fault> {
        // Never an empty list for an answer that is none: it would read as if there were nothing.
        let other = |asked: &str| {
            let why = format!("{asked} answered something else");
            Err(Fault::new(ErrorCode::Internal, why))
        };
        let Answer::Engine(engine) = call(Op::EngineStatus)? else {
            return other("engine.status");
        };
        let Answer::Containers(containers) = call(Op::ContainerList)? else {
            return other("container.list");
        };
        let Answer::Images(images) = call(Op::ImageList)? else {
            return other("image.list");
        };
        let Answer::Volumes(volumes) = call(Op::VolumeList)? else {
            return other("volume.list");
        };
        let disk = match call(Op::DiskUsage) {
            Ok(Answer::Disk(d)) => Some(d),
            _ => None,
        };
        let reclaimable = match call(Op::DiskReclaim {
            dry_run: true,
            volumes: true,
        }) {
            Ok(Answer::Reclaimed(r)) => Some(r),
            _ => None,
        };
        Ok(Snapshot {
            engine,
            containers,
            images,
            volumes,
            disk,
            reclaimable,
        })
    }
}

/// A pull seen on the stream, whoever started it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pulling {
    /// The pull, folded from its steps.
    pub pull: Pull,
    /// When its image was ready (the event's time), once it is: a surface says the line a moment longer.
    pub ready_ms: Option<u64>,
}

/// What a client knows of the engine: what it said, folded.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EngineModel {
    /// Its view. Its `needs_you` is [`EngineModel::notices`], which the fold keeps it equal to (for the words made
    /// from the view alone, such as the step a wake failed at): never read or set apart from them.
    pub engine: Option<EngineView>,
    /// Every container, in the engine's order.
    pub containers: Vec<Container>,
    /// Every image.
    pub images: Vec<ImageView>,
    /// Every volume.
    pub volumes: Vec<VolumeView>,
    /// What it holds on disk.
    pub disk: Option<DiskView>,
    /// What a clean-up with volumes would remove (the engine's dry run); [`images_only`] is the one without.
    pub reclaimable: Option<DiskReclaimView>,
    /// The notices that stand: the engine's view's on loading, then each `needs-you` event in order.
    pub notices: Vec<NeedsYouView>,
    /// A pull in flight, or the one that just ended. A pull that failed (its notice) is no longer on its way.
    pub pull: Option<Pulling>,
    /// When the engine was seen to begin waking (an event's time, or the read's), while it wakes.
    pub waking_since_ms: Option<u64>,
    /// The number of the next event this model expects: where a new connection resumes. `None` before a snapshot
    /// from an engine that numbers its events.
    pub next: Option<u64>,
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

/// Sets `slot` to `value`. Whether it moved.
fn set<T: PartialEq>(slot: &mut T, value: T) -> bool {
    let moved = *slot != value;
    *slot = value;
    moved
}

impl EngineModel {
    /// The engine read whole at `at_ms`: everything it says replaces what was known, and the events follow from
    /// its `seq`. A pull in flight stays (no list says pulls).
    pub fn load(&mut self, s: Snapshot, at_ms: u64) {
        self.next = s.engine.seq;
        self.engine = None;
        self.set_engine(s.engine, at_ms);
        self.containers = Container::all(s.containers);
        crate::restarting::tell(&mut self.containers, &self.notices);
        self.images = s.images;
        self.volumes = s.volumes;
        self.disk = s.disk;
        self.reclaimable = s.reclaimable;
    }

    /// The engine's view as it now is, said at `at_ms` (an event's time, or when `engine.status` answered). The
    /// first view brings the notices that stand; after it, the `needs-you` events keep them. Whether it changed.
    pub fn set_engine(&mut self, mut v: EngineView, at_ms: u64) -> bool {
        let waking = match (v.vm, self.engine.as_ref().map(|e| e.vm)) {
            (VmPhase::Waking, Some(VmPhase::Waking)) => self.waking_since_ms,
            (VmPhase::Waking, _) => Some(at_ms),
            _ => None,
        };
        let notices = std::mem::take(&mut v.needs_you);
        let first = self.engine.is_none();
        let mut changed = set(&mut self.waking_since_ms, waking);
        if first {
            changed |= set(&mut self.notices, notices);
        }
        // The `seq` is said only in a read's answer, never in an event: kept in `next`, not on the view.
        v.seq = None;
        v.needs_you.clone_from(&self.notices);
        changed | set(&mut self.engine, Some(v))
    }

    /// Folds one event in, and says whether anything kept here changed (a replay of an event already folded changes
    /// nothing). An exec's end and an event this does not know change nothing.
    pub fn apply(&mut self, event: &Event) -> bool {
        self.next = Some(self.next.map_or(event.seq + 1, |n| n.max(event.seq + 1)));
        let at = event.at_ms;
        match &event.kind {
            EventKind::Engine(v) => self.set_engine(v.clone(), at),
            EventKind::Container(c) => self.container(c),
            EventKind::ContainerRemoved { id } => drop_where(&mut self.containers, |c| c.id == *id),
            EventKind::Image(i) => put(&mut self.images, i, |x| x.digest == i.digest),
            EventKind::ImageRemoved { digest } => {
                drop_where(&mut self.images, |i| i.digest == *digest)
            }
            EventKind::Volume(v) => put(&mut self.volumes, v, |x| x.name == v.name),
            EventKind::VolumeRemoved { name } => drop_where(&mut self.volumes, |v| v.name == *name),
            EventKind::Disk { disk, reclaimable } => {
                set(&mut self.disk, Some(*disk))
                    | set(&mut self.reclaimable, Some(reclaimable.clone()))
            }
            EventKind::NeedsYou(n) => self.notice(n),
            EventKind::Pull(step) => self.pulled(step, at),
            EventKind::Wake { container, .. } => self.woke(event, container.as_deref()),
            EventKind::Stats(sample) => self.measured(sample),
            EventKind::ExecExited { .. } | EventKind::Unknown => false,
        }
    }

    /// A container's view as it now is. What was told of it stays, but not that it rests once it has moved.
    fn container(&mut self, view: &ContainerView) -> bool {
        let had = self.containers.iter().find(|c| c.id == view.id);
        let told = had.map_or_else(Told::default, |had| Told {
            rests: had.told.rests && had.phase == view.phase,
            ..had.told
        });
        let now = Container {
            view: view.clone(),
            told,
            failures: had.map_or(0, |had| had.failures),
        };
        put(&mut self.containers, &now, |x| x.id == view.id)
    }

    /// A notice raised or taken back. A pull that failed is no longer on its way: its notice says so.
    fn notice(&mut self, n: &NeedsYouView) -> bool {
        let before = self.notices.clone();
        needs::apply(&mut self.notices, n.clone());
        crate::restarting::tell(&mut self.containers, &self.notices);
        let failed = needs::Kind::of(&n.kind) == needs::Kind::PullFailed && !n.cleared;
        let dropped = failed && self.pull.take().is_some();
        if let Some(e) = self.engine.as_mut() {
            e.needs_you.clone_from(&self.notices);
        }
        dropped || before != self.notices
    }

    /// A step of a pull: a `resolved` step starts a new one.
    fn pulled(&mut self, step: &PullProgress, at_ms: u64) -> bool {
        let before = self.pull.clone();
        let p = self.pull.get_or_insert_with(Pulling::default);
        if matches!(step, PullProgress::Resolved { .. }) {
            p.ready_ms = None;
        }
        p.pull.apply(step);
        if p.pull.is_ready() {
            p.ready_ms = Some(at_ms);
        }
        before != self.pull
    }

    /// A wake seen go by: kept where the engine keeps it (on the container it woke, or on the engine), so that a
    /// view that has not been sent again yet says the same wake.
    fn woke(&mut self, event: &Event, container: Option<&str>) -> bool {
        let Some((wake, _)) = crate::wake::of_event(&event.kind, event.at_ms) else {
            return false;
        };
        let slot = match container {
            Some(who) => self
                .containers
                .iter_mut()
                .find(|c| c.id == who || c.name == who || c.id.starts_with(who))
                .map(|c| &mut c.last_wake),
            None => self.engine.as_mut().map(|e| &mut e.last_wake),
        };
        slot.is_some_and(|slot| set(slot, Some(wake)))
    }

    /// A sample of the meters: each running container's memory, and the VM's footprint (which the engine's view is
    /// sent again only when its phase moves). Whether a figure moved.
    pub fn measured(&mut self, sample: &StatsView) -> bool {
        let mut changed = false;
        for s in &sample.containers {
            if let Some(c) = self.containers.iter_mut().find(|c| c.id == s.id) {
                changed |= set(&mut c.memory_bytes, Some(s.memory_bytes));
            }
        }
        if let (Some(f), Some(v)) = (sample.footprint_bytes, self.engine.as_mut()) {
            changed |= set(&mut v.footprint_bytes, f);
        }
        changed
    }

    /// The pull a surface says at `now_ms`: one in flight, or one whose image was ready less than `shown_ms` ago.
    #[must_use]
    pub fn pull_shown(&self, now_ms: u64, shown_ms: u64) -> Option<&Pulling> {
        self.pull.as_ref().filter(|p| {
            p.ready_ms
                .is_none_or(|at| now_ms.saturating_sub(at) < shown_ms)
        })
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
