//! Everything the screen is drawn from. Plain data: the engine's views as they last came, and what the person
//! has chosen (the row, the filter, the order).

use crate::screens::{Ask, Screen, Shelf};
use doze_containers_client::control::{ContainerPhase, ContainerStatsView, VmPhase, WakeView};
use doze_containers_view::Container;
use doze_containers_view::Here;
use doze_containers_view::fold::EngineModel;
use doze_containers_view::top::{self, Group, Sort, Table};
use doze_containers_view::{Invocation, Os};

/// This machine's architecture, in the names images carry.
fn arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        other => other,
    }
}

/// Whether the engine answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// Connected (or about to be: the first answer has not come yet).
    Up,
    /// Nothing answers: why.
    Down(String),
}

/// The filter (`/`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Filter {
    /// Its words.
    pub text: String,
    /// It is being typed: keys go to it.
    pub typing: bool,
}

/// A wake seen go by on the stream, kept while the header says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Woke {
    /// The wake.
    pub wake: WakeView,
    /// The id of the container it was of, when it was one's own.
    pub container: Option<String>,
}

/// The state of the live view.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    /// How the program was typed.
    pub inv: Invocation,
    /// The system, for the words that differ.
    pub os: Os,
    /// The person's zone, in seconds east of UTC, for the times of log lines; `None`: not known (said in UTC).
    pub zone: Option<i32>,
    /// How far a name gets on this machine (the edge looks): off, addresses are ports; fronted, a web container's name needs
    /// no port.
    pub here: Here,
    /// This program's version, shown until the engine says its own.
    pub version: String,
    /// Colour is used (a terminal, no `NO_COLOR`, no `--no-color`).
    pub color: bool,
    /// Now, in milliseconds since the epoch, as of the last message.
    pub now_ms: u64,
    /// Whether the engine answers.
    pub link: Link,
    /// What the engine said, folded: the same model the app's hub keeps (`doze_containers_view::fold`), read
    /// through this as if its own fields (`engine`, `containers`, `disk`, `images`, `notices`, `pull`, …).
    pub known: EngineModel,
    /// The last sample of each running one.
    pub stats: Vec<ContainerStatsView>,
    /// The last wake seen, while it is fresh.
    pub woke: Option<Woke>,
    /// The wake in flight has had its step told by an event: the stream says the steps, so nothing asks.
    pub steps_by_event: bool,
    /// When `engine.status` was last asked for the step.
    pub asked_ms: u64,
    /// The selected container's id.
    pub selected: Option<String>,
    /// The selection stands on this group's heading in the list, not on a container: ⏎ opens the group's screen.
    /// `selected` is then the first of its containers.
    pub on_group: Option<doze_containers_view::container::GroupKind>,
    /// Where the person is on a group's screen, and what was read for it, while it is open.
    pub stack: Option<crate::stack::Stack>,
    /// The person's home folder, as the edge found it: a path under it is said with `~`.
    pub home: Option<String>,
    /// The filter.
    pub filter: Filter,
    /// The log being read, while its screen is open.
    pub logs: Option<crate::logs::Logs>,
    /// Where the person is in a container's files, while that pane of its details is open.
    pub files: Option<crate::files::Files>,
    /// The order inside a group.
    pub sort: Sort,
    /// This machine's architecture in the engine's names (`arm64`, `amd64`): an image built for another runs
    /// translated.
    pub arch: String,
    /// The last lines read of the container on the details screen, for why it stopped: its id and the lines, or why
    /// they could not be read.
    pub why: Option<(String, Result<Vec<String>, String>)>,
    /// The window's columns and rows, as its owner says them: how far a pane scrolls, and whether there is a panel
    /// beside the list.
    pub size: Option<(u16, u16)>,
    /// The screen to go back to from a container's details, when they were not opened from the list.
    pub(crate) back: Option<crate::screens::Screen>,
    /// The names of the containers the person points at, by id: one that is made anew is found again by it.
    pub(crate) pointed: Vec<(String, String)>,
    /// The selected container went, and the person has not moved or been told since.
    pub(crate) gone: Option<crate::selection::Gone>,
    /// Where the selection stood in the list shown.
    pub(crate) selected_at: usize,
    /// Secrets are shown on the details screen (`v`).
    pub(crate) reveal: bool,
    /// What those lines were last read for: the container, its state, its wakes and the ten-second turn.
    pub(crate) tailed: Option<(String, ContainerPhase, u64, u64)>,
    /// The screen the person is on.
    pub screen: Screen,
    /// Where the person is on the images, volumes and disk screens.
    pub shelf: Shelf,
    /// Where the person is on the settings screen, and the settings as last read.
    pub prefs: crate::prefs::Prefs,
    /// The `:` line, while it is typed.
    pub go_to: Option<String>,
    /// The question on screen, until it is answered.
    pub ask: Option<Ask>,
    /// The layers of the pull on its way are listed in place of the table (`p`).
    pub pull_open: bool,
    /// What the engine held when the clean-up in flight was asked for.
    pub cleaning_from: Option<u64>,
    /// The containers asked to stop and not yet said to have, by id: their rows say so, in place.
    pub stopping: Vec<String>,
    /// The container asked to be removed that leaves an unnamed volume behind, and what is said of that once it has
    /// gone.
    pub(crate) leaves: Option<(String, String)>,
    /// The sheet of keys is open (`?`), this far down.
    pub sheet: Option<usize>,
    /// What a key did (something removed), and when, while it is said.
    pub said: Option<(String, u64)>,
    /// What the engine refused, and when, while it is said.
    pub refused: Option<(String, u64)>,
    /// The person asked to leave.
    pub quit: bool,
    /// The person asked to leave while something was under way, and is told what.
    pub leaving: bool,
    /// What leaving would cut in half.
    pub under_way: Vec<crate::leave::UnderWay>,
    /// The search box, while it is open.
    pub palette: Option<crate::palette::Palette>,
    /// Since when an answer of the engine is awaited, while one is.
    pub(crate) waiting: Option<u64>,
    /// When the engine last said anything.
    pub(crate) heard_ms: u64,
    /// When it was last asked whether it is there.
    pub(crate) knocked_ms: u64,
    /// While nothing answers: how many times the view has tried again by itself, and when it last did.
    pub(crate) retried: (u32, u64),
    /// What has been seen of each container since the view opened, by id.
    pub history: std::collections::BTreeMap<String, crate::history::History>,
}

impl std::ops::Deref for Model {
    type Target = EngineModel;
    fn deref(&self) -> &EngineModel {
        &self.known
    }
}

impl std::ops::DerefMut for Model {
    fn deref_mut(&mut self) -> &mut EngineModel {
        &mut self.known
    }
}

impl Model {
    /// The view before anything has answered.
    #[must_use]
    pub fn new(inv: Invocation, os: Os, version: &str, color: bool, now_ms: u64) -> Model {
        Model {
            inv,
            os,
            zone: None,
            here: Here::Ports,
            version: version.to_owned(),
            color,
            now_ms,
            link: Link::Up,
            known: EngineModel::default(),
            stats: Vec::new(),
            woke: None,
            steps_by_event: false,
            asked_ms: 0,
            selected: None,
            on_group: None,
            stack: None,
            home: None,
            filter: Filter::default(),
            logs: None,
            files: None,
            sort: Sort::default(),
            arch: arch().to_owned(),
            why: None,
            size: None,
            reveal: false,
            pointed: Vec::new(),
            gone: None,
            selected_at: 0,
            back: None,
            tailed: None,
            screen: Screen::default(),
            shelf: Shelf::default(),
            prefs: crate::prefs::Prefs::default(),
            go_to: None,
            ask: None,
            pull_open: false,
            cleaning_from: None,
            stopping: Vec::new(),
            leaves: None,
            sheet: None,
            said: None,
            refused: None,
            quit: false,
            leaving: false,
            under_way: Vec::new(),
            palette: None,
            waiting: Some(now_ms),
            heard_ms: now_ms,
            knocked_ms: now_ms,
            retried: (0, 0),
            history: std::collections::BTreeMap::new(),
        }
    }

    /// The table as it is shown: grouped, filtered, ordered.
    #[must_use]
    pub fn groups(&self) -> Vec<Group> {
        top::groups(&Table {
            containers: &self.containers,
            stats: &self.stats,
            stopping: &self.stopping,
            filter: &self.filter.text,
            sort: self.sort,
            inv: &self.inv,
            now_ms: self.now_ms,
            here: self.here,
        })
    }

    /// The ids of the rows shown, top to bottom.
    #[must_use]
    pub fn shown(&self) -> Vec<String> {
        self.groups()
            .into_iter()
            .flat_map(|g| g.rows.into_iter().map(|r| r.id))
            .collect()
    }

    /// The pull the header says: one on its way, or one whose image was ready a moment ago.
    #[must_use]
    pub fn pulling(&self) -> Option<&doze_containers_view::fold::Pulling> {
        self.pull_shown(self.now_ms, top::WOKE_SHOWN_MS)
    }

    /// The selected container.
    #[must_use]
    pub fn selected(&self) -> Option<&Container> {
        let id = self.selected.as_ref()?;
        self.containers.iter().find(|c| c.id == *id)
    }

    /// The engine's VM phase, when it has answered and still does.
    #[must_use]
    pub fn vm(&self) -> Option<VmPhase> {
        match self.link {
            Link::Up => self.engine.as_ref().map(|e| e.vm),
            Link::Down(_) => None,
        }
    }

    /// For how long the engine has not answered, in milliseconds, once that is worth saying. It takes the connection and
    /// says nothing: one that is not there at all is [`Link::Down`].
    #[must_use]
    pub fn silent_ms(&self) -> Option<u64> {
        let since = self.waiting.filter(|_| self.link == Link::Up)?;
        let ms = self.now_ms.saturating_sub(since);
        (ms >= top::SILENT_MS).then_some(ms)
    }

    /// Whether the engine should be saying something every few seconds: how much the running ones use.
    pub(crate) fn hears(&self) -> bool {
        let running = self.engine.as_ref().is_some_and(|e| e.running > 0);
        running && self.vm() == Some(VmPhase::Awake)
    }

    /// Whether something on screen is on its way (the ring turns, a row says waking).
    #[must_use]
    pub fn moving(&self) -> bool {
        !self.stopping.is_empty()
            || matches!(self.vm(), Some(VmPhase::Waking | VmPhase::Stopping))
            || self
                .containers
                .iter()
                .any(|c| c.phase == ContainerPhase::Waking)
    }

    /// The container whose facts are on screen: on its details, or in the panel beside the list.
    fn told_of(&self) -> Option<&Container> {
        use doze_containers_view::top::details::Pane;
        if self.logs.is_some() {
            return None;
        }
        match &self.screen {
            Screen::Details { pane, .. } if *pane == Pane::Facts => self.detailed(),
            Screen::Containers => {
                let (w, h) = self.size?;
                let window = ratatui_core::layout::Rect::new(0, 0, w, h);
                self.selected().filter(|_| crate::draw_home::fits(window))
            }
            _ => None,
        }
    }

    /// Whether a figure in seconds is on screen: a fresh wake, a refusal that will go, a countdown to sleep, an
    /// age under a minute.
    fn counting(&self) -> bool {
        let young = |at: Option<u64>| at.is_some_and(|at| self.now_ms.saturating_sub(at) < 60_000);
        let engine = self.engine.as_ref();
        let counts = |c| {
            let all = &self.containers;
            doze_containers_view::list::counts_down(c, all, engine, self.now_ms)
        };
        self.woke.is_some()
            || self.told_of().is_some_and(counts)
            || self.refused.is_some()
            || self.said.is_some()
            || self.pulling().is_some_and(|p| p.ready_ms.is_some())
            || engine.is_some_and(|e| {
                young(e.since_ms)
                    || (e.vm == VmPhase::Awake && e.running == 0 && e.sleeps_at_ms.is_some())
            })
            || self.containers.iter().any(|c| match c.phase {
                ContainerPhase::Asleep => young(c.slept_at_ms),
                ContainerPhase::Created | ContainerPhase::Exited => false,
                _ => young(c.started_ms),
            })
    }

    /// How long until the screen would change by time alone, in milliseconds: a tenth of a second while something
    /// moves, a second while a figure counts in seconds, otherwise the next whole minute (an age turns over).
    #[must_use]
    pub fn tick_after_ms(&self) -> u64 {
        if self.moving() {
            top::RING_MS
        } else if self.counting() || matches!(self.link, Link::Down(_)) || self.waiting.is_some() {
            1000
        } else {
            let minute = 60_000 - self.now_ms % 60_000;
            // The next sample is there long before, and puts this off.
            let missed = self.heard_ms + top::MISSED_MS;
            match self.hears() {
                true => minute.min(missed.saturating_sub(self.now_ms).max(1)),
                false => minute,
            }
        }
    }
}
