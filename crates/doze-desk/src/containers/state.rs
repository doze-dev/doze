//! What the engine has said, folded: its view, its containers, what it keeps, its notices, a pull in flight.
//! [`EngineState::apply`] is pure (the event carries its own time), so every in-between of a transition can be
//! tested frame by frame.

use doze_containers_client::control::{
    ContainerView, DiskReclaimView, DiskView, EngineView, Event, EventKind, ImageView,
    NeedsYouView, VmPhase, VolumeView,
};
use doze_containers_view::{fold::Fold, pull::Pull};

/// Whether the engine answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reach {
    /// Not looked for yet.
    #[default]
    Unknown,
    /// Nothing answers, and there is no socket: no engine is set up for this Doze home.
    NoEngine,
    /// Nothing answers at its socket: the engine is set up and its daemon is not running (which costs nothing;
    /// connecting would start an activated one, so the app does not keep trying in a loop).
    Stopped,
    /// It answers.
    Connected,
    /// It answered, and the connection went away.
    Lost,
}

/// The engine as the app last heard it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EngineState {
    /// Whether it answers.
    pub reach: Reach,
    /// Its view.
    pub engine: Option<EngineView>,
    /// Every container, in the engine's order.
    pub containers: Vec<ContainerView>,
    /// Every image.
    pub images: Vec<ImageView>,
    /// Every volume.
    pub volumes: Vec<VolumeView>,
    /// What it holds on disk.
    pub disk: Option<DiskView>,
    /// What a clean-up with volumes would remove (the engine's dry run: nothing goes); its images alone are the
    /// clean-up the images page offers (`doze_containers_view::fold::images_only`).
    pub dry_run: Option<DiskReclaimView>,
    /// The notices that stand.
    pub standing: Vec<NeedsYouView>,
    /// A pull in flight, or the one that just ended.
    pub pull: Option<Pull>,
    /// When the engine was seen to begin waking (the event's time), while it wakes.
    pub waking_since_ms: Option<u64>,
    /// The last event's number: where a new connection asks to be told from.
    pub seq: Option<u64>,
    /// Each container's last meters sample (CPU, processes, memory), kept after it sleeps: its last figures.
    pub meters: Vec<doze_containers_client::control::ContainerStatsView>,
    /// The VM's memory and its containers' CPU over the last minutes, for the side list's corner.
    pub vm: super::vitals::VmSeries,
    /// Each container's readings over the last minute it was sampled, for its page's charts.
    pub history: super::live::History,
    /// When the pull last moved (the event's time): a finished pull's line goes a few seconds later.
    pub pull_at_ms: Option<u64>,
    /// A doze program holds the front door here (the names registry says so, looked at on the hub's refresh): a web
    /// container's name needs no port (docs/containers/addresses.md). The one answer the list, a container's page and
    /// its menus all read, so they never show the same container at two addresses.
    pub fronted: bool,
    /// The engine was uninstalled on purpose (its note in the install record), read while nothing answers: what tells
    /// "you removed it" from "not set up" (both offer Set up, which clears it). `None` while it answers.
    pub uninstalled: Option<doze_containers_client::uninstalled::Uninstalled>,
    /// The containers whose doze stack turned them off (`doze off <block>`): the stack's daemon says so, the engine
    /// keeps them asleep and cannot tell. Filled as the hub reads it (`crate::Hub::engine`).
    pub stack_off: Vec<String>,
}

impl EngineState {
    /// The engine's view, with its standing notices: what a new connection reads first.
    pub fn set_engine(&mut self, v: EngineView, at_ms: u64) {
        match (v.vm, self.engine.as_ref().map(|e| e.vm)) {
            (VmPhase::Waking, Some(VmPhase::Waking)) => {}
            (VmPhase::Waking, _) => self.waking_since_ms = Some(at_ms),
            _ => self.waking_since_ms = None,
        }
        if self.engine.is_none() {
            self.standing.clone_from(&v.needs_you);
        }
        self.engine = Some(v);
    }

    /// Folds one event in (the engine's view, a pull, a wake and the meters here; the rest by the one fold every
    /// surface shares, `doze_containers_view::fold`). Says whether anything a page shows changed.
    pub fn apply(&mut self, event: &Event) -> bool {
        self.seq = Some(self.seq.map_or(event.seq, |s| s.max(event.seq)));
        match &event.kind {
            EventKind::Engine(v) => {
                let before = self.engine.clone();
                self.set_engine(v.clone(), event.at_ms);
                before != self.engine
            }
            EventKind::Pull(step) => {
                self.pull.get_or_insert_with(Pull::default).apply(step);
                self.pull_at_ms = Some(event.at_ms);
                true
            }
            EventKind::Wake {
                cause,
                took_ms,
                stages,
                container,
                ..
            } => self.woke(cause, *took_ms, stages, container.as_deref(), event.at_ms),
            EventKind::Stats(sample) => self.measured(sample, event.at_ms),
            kind => {
                if let EventKind::ContainerRemoved { id } = kind {
                    self.history.forget(id);
                }
                Fold {
                    engine: &mut self.engine,
                    containers: &mut self.containers,
                    images: &mut self.images,
                    volumes: &mut self.volumes,
                    disk: &mut self.disk,
                    reclaimable: &mut self.dry_run,
                    notices: Some(&mut self.standing),
                }
                .apply(kind)
            }
        }
    }

    /// A sample of the meters: what each running container holds now. Says whether a figure moved.
    pub fn measured(
        &mut self,
        sample: &doze_containers_client::control::StatsView,
        at_ms: u64,
    ) -> bool {
        let mut changed = false;
        for s in &sample.containers {
            self.history.push(s, at_ms);
            match self.meters.iter_mut().find(|m| m.id == s.id) {
                Some(m) if m != s => {
                    *m = s.clone();
                    changed = true;
                }
                Some(_) => {}
                None => {
                    self.meters.push(s.clone());
                    changed = true;
                }
            }
        }
        for s in &sample.containers {
            if let Some(c) = self.containers.iter_mut().find(|c| c.id == s.id)
                && c.memory_bytes != Some(s.memory_bytes)
            {
                c.memory_bytes = Some(s.memory_bytes);
                changed = true;
            }
        }
        // The VM's footprint, which the engine's view is sent again only when its phase moves, comes in each sample.
        if let (Some(f), Some(v)) = (sample.footprint_bytes, self.engine.as_mut())
            && v.footprint_bytes != f
        {
            v.footprint_bytes = f;
            changed = true;
        }
        if let Some(v) = self.engine.as_ref().filter(|v| v.vm == VmPhase::Awake) {
            let cpu: f64 = sample.containers.iter().filter_map(|s| s.cpu_percent).sum();
            #[allow(clippy::cast_precision_loss)] // WHY: bytes on a chart; f64 holds 2^53 exactly
            self.vm.push(v.footprint_bytes as f64, cpu);
            changed = true;
        }
        changed
    }

    /// A wake seen go by: kept where the engine keeps it (on the container it woke, or on the engine), so that
    /// a view that has not yet been sent again says the same wake.
    fn woke(
        &mut self,
        cause: &str,
        took_ms: u64,
        stages: &[(String, u64)],
        container: Option<&str>,
        at_ms: u64,
    ) -> bool {
        let wake = doze_containers_client::control::WakeView {
            cause: cause.to_owned(),
            took_ms,
            stages: stages.to_vec(),
            at_ms,
            client: None,
        };
        let slot = match container {
            Some(who) => self
                .containers
                .iter_mut()
                .find(|c| c.id == who || c.name == who || c.id.starts_with(who))
                .map(|c| &mut c.last_wake),
            None => self.engine.as_mut().map(|e| &mut e.last_wake),
        };
        match slot {
            Some(slot) if slot.as_ref() != Some(&wake) => {
                *slot = Some(wake);
                true
            }
            _ => false,
        }
    }

    /// Whether a doze program holds the front door, as the hub last looked (`crate::Hub::refresh`). Says whether it
    /// moved. Nothing else sets it: a connection to the engine coming or going leaves it as it was.
    pub fn front_door(&mut self, held: bool) -> bool {
        let moved = self.fronted != held;
        self.fronted = held;
        moved
    }

    /// The connection went away: what was known stays on the page, marked lost.
    pub fn lost(&mut self) {
        if self.reach == Reach::Connected {
            self.reach = Reach::Lost;
        }
    }

    /// What the Images page's clean-up removes: every image no container uses, every volume kept (the engine's dry
    /// run's images alone).
    #[must_use]
    pub fn clean_up(&self) -> Option<DiskReclaimView> {
        self.dry_run
            .as_ref()
            .map(doze_containers_view::fold::images_only)
    }

    /// Whether there is nothing of containers to show: no engine, or one that holds no container.
    #[must_use]
    pub fn unused(&self) -> bool {
        self.containers.is_empty()
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
