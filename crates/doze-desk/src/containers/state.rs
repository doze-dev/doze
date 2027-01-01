//! What the engine has said, folded by the one fold every surface shares (`doze_containers_view::fold`), and what
//! the app keeps beside it (whether it answers, the meters' history, the front door). [`EngineState::apply`] is
//! pure (the event carries its own time), so every in-between of a transition can be tested frame by frame.

use doze_containers_client::control::{DiskReclaimView, Event, EventKind, VmPhase};
use doze_containers_view::Here;
use doze_containers_view::fold::{EngineModel, Snapshot};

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

/// The engine as the app last heard it: the shared model ([`EngineModel`], read through this as if its own
/// fields: `engine`, `containers`, `images`, `notices`, `pull`, `next`, …) and the app's own state beside it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EngineState {
    /// What the engine said, folded: the same model the terminal UI keeps.
    pub known: EngineModel,
    /// Whether it answers.
    pub reach: Reach,
    /// How many times an engine was read whole, once on each connection. Another number is maybe another engine: a
    /// container's name, a volume's and a setting asked about before may be of the one that went.
    pub readings: u64,
    /// When it last said anything, in milliseconds.
    pub heard_ms: u64,
    /// It runs and answers nothing ([`Reach::Lost`] with its connection open): since when, in milliseconds.
    pub hangs_since: Option<u64>,
    /// Each container's last meters sample (CPU, processes, memory), kept after it sleeps: its last figures.
    pub meters: Vec<doze_containers_client::control::ContainerStatsView>,
    /// The VM's memory and its containers' CPU over the last minutes, for the side list's corner.
    pub vm: super::vitals::VmSeries,
    /// Each container's readings over the last minute it was sampled, for its page's charts.
    pub history: super::live::History,
    /// How far a name gets on this machine (looked at on the hub's refresh): off, a container is said by its published
    /// port; fronted, a web container's name needs no port (docs/addresses.md). The one answer the list, a container's
    /// page and
    /// its menus all read, so they never show the same container at two addresses.
    pub here: Here,
    /// The engine was uninstalled on purpose (its note in the install record), read while nothing answers: what tells
    /// "you removed it" from "not set up" (both offer Set up, which clears it). `None` while it answers.
    pub uninstalled: Option<doze_containers_client::uninstalled::Uninstalled>,
    /// The containers whose doze stack turned them off (`doze off <block>`): the stack's daemon says so, the engine
    /// keeps them asleep and cannot tell. Filled as the hub reads it (`crate::Hub::engine`).
    pub stack_off: Vec<String>,
    /// The containers stacks share, for the counts (`super::Census`): doze's daemon for them says how each is, and the
    /// engine may not hold it. Filled as the hub reads it (`crate::Hub::engine`).
    pub shared: Vec<super::Counted>,
    /// The engine's settings as last read (`crate::Hub::engine_settings`) or as its last change answered. The engine
    /// tells no event for them: `super::settings` says when they are read.
    pub settings: super::settings::Kept,
}

impl std::ops::Deref for EngineState {
    type Target = EngineModel;
    fn deref(&self) -> &EngineModel {
        &self.known
    }
}

impl std::ops::DerefMut for EngineState {
    fn deref_mut(&mut self) -> &mut EngineModel {
        &mut self.known
    }
}

impl EngineState {
    /// An engine read whole on a new connection, at `at_ms`: what an engine before it held goes, in one step, and it
    /// answers. What is kept beside the fold stays for the containers it still holds. A pull is forgotten: no list says
    /// one, and one that goes on tells its next step.
    pub fn read_anew(&mut self, s: Snapshot, at_ms: u64) {
        self.known.pull = None;
        self.known.load(s, at_ms);
        let held = &self.known.containers;
        self.meters.retain(|m| held.iter().any(|c| c.id == m.id));
        self.history.keep(|id| held.iter().any(|c| c.id == id));
        self.readings += 1;
        (self.heard_ms, self.hangs_since) = (at_ms, None);
        self.reach = Reach::Connected;
    }

    /// Whether the yes to a question put at reading `readings` may be sent.
    ///
    /// # Errors
    /// Why not, in a sentence: the engine does not answer, or was read again since and may be another.
    pub fn still(&self, readings: u64) -> Result<(), &'static str> {
        if self.readings != readings {
            return Err(super::last_word::READ_AGAIN);
        }
        match self.reach {
            Reach::Lost => Err(super::last_word::NOT_SENT),
            _ => Ok(()),
        }
    }

    /// Folds one event in: the shared fold, then what the app keeps beside it (a sample's history, a removed
    /// container's charts). Says whether anything a page shows changed.
    pub fn apply(&mut self, event: &Event) -> bool {
        let mut changed = self.known.apply(event);
        match &event.kind {
            EventKind::Stats(sample) => changed |= self.sampled(sample, event.at_ms),
            EventKind::ContainerRemoved { id } => self.history.forget(id),
            _ => {}
        }
        changed
    }

    /// A sample of the meters from the `stats` stream: the shared fold's figures, and the app's history of them.
    /// Says whether a figure moved.
    pub fn measured(
        &mut self,
        sample: &doze_containers_client::control::StatsView,
        at_ms: u64,
    ) -> bool {
        let changed = self.known.measured(sample);
        self.sampled(sample, at_ms) || changed
    }

    /// What the app keeps of a sample: each container's last figures and its chart, and the VM's.
    fn sampled(&mut self, sample: &doze_containers_client::control::StatsView, at_ms: u64) -> bool {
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
        if let Some(v) = self
            .known
            .engine
            .as_ref()
            .filter(|v| v.vm == VmPhase::Awake)
        {
            let cpu: f64 = sample.containers.iter().filter_map(|s| s.cpu_percent).sum();
            #[allow(clippy::cast_precision_loss)] // WHY: bytes on a chart; f64 holds 2^53 exactly
            self.vm.push(v.footprint_bytes as f64, cpu);
            changed = true;
        }
        changed
    }

    /// How far a name gets here, as the hub last looked (`crate::Hub::refresh`). Says whether it moved. Nothing else sets it: a connection to the engine coming or going leaves it as it was.
    pub fn names_here(&mut self, here: Here) -> bool {
        let moved = self.here != here;
        self.here = here;
        moved
    }

    /// Which containers' names have no address of their own, as the registry `names` has them. Says whether that moved.
    pub fn name_addresses(&mut self, names: &doze_names::peek::Peek, net: doze_names::Net) -> bool {
        let before: Vec<bool> = self.told_at_localhost();
        doze_containers_view::addresses(&mut self.known.containers, names, net);
        before != self.told_at_localhost()
    }

    fn told_at_localhost(&self) -> Vec<bool> {
        let all = self.known.containers.iter();
        all.map(|c| c.told.at_localhost).collect()
    }

    /// The connection went away: what was known stays on the page, marked lost.
    pub fn lost(&mut self) {
        self.hangs_since = None;
        if self.reach == Reach::Connected {
            self.reach = Reach::Lost;
        }
    }

    /// `has not answered for 3m`, while it runs and answers nothing.
    #[must_use]
    pub fn silence(&self, now_ms: u64) -> Option<String> {
        let quiet = now_ms.saturating_sub(self.hangs_since?);
        let quiet = std::time::Duration::from_millis(quiet);
        Some(format!("has not answered for {}", doze_display::ago(quiet)))
    }

    /// It answers: whether that is news.
    #[cfg_attr(
        not(unix),
        allow(dead_code, reason = "the hub follows no engine there yet")
    )]
    pub(crate) fn answers(&mut self) -> bool {
        let hung = self.hangs_since.take().is_some();
        if hung && self.reach == Reach::Lost {
            self.reach = Reach::Connected;
        }
        hung
    }

    /// It was asked and does not answer, with its connection open: whether that is news.
    #[cfg_attr(
        not(unix),
        allow(dead_code, reason = "the hub follows no engine there yet")
    )]
    pub(crate) fn hangs(&mut self) -> bool {
        if self.reach != Reach::Connected {
            return false;
        }
        (self.reach, self.hangs_since) = (Reach::Lost, Some(self.heard_ms));
        true
    }

    /// What the Images page's clean-up removes: every image no container uses, every volume kept (the engine's dry
    /// run's images alone).
    #[must_use]
    pub fn clean_up(&self) -> Option<DiskReclaimView> {
        self.reclaimable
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
