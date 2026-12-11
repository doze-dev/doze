//! The Containers tab (storyboard app-06 to app-09): its side list (Containers, Images, Volumes, Engine), the
//! containers by group as the stack List view's rows, one container's page with a service page's cards, the images
//! and volumes, and the engine's page. Every word is doze-desk's (`doze_desk::containers`, from
//! `doze-containers-view`); this keeps only where the person is and what a button is doing.
//!
//! Looking wakes nothing: the pages read what the hub folded. A switch, a page's button or the engine's Sleep and
//! Wake are one engine operation each, asked off the UI thread; what changed arrives as the engine's events.

mod corner;
mod default;
mod engine;
mod keys;
pub(crate) mod list;
mod logs;
mod page;
mod parts;
pub(crate) mod routed;
mod shelf;
mod undo;

use doze_containers_view::page::Verb;
use doze_containers_view::shelf::VolumeLine;
use doze_desk::Hub;
use doze_desk::containers::tools::{DockerCard, Said, Tool};
use doze_desk::containers::{
    self as words, Ask, ContainerPage, EnginePage, EngineState, ImagesPage, ListPage, Pane,
    SideItem,
};
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, IntoElement, Render, Window, div,
    prelude::*, px,
};

use crate::actions::{
    Back, CloseOverlay, CopyAddress, FilterRows, MoveDown, MoveUp, OpenService, RowLogs, SleepIt,
    ToggleService,
};
use crate::theme::tokens;

/// What the tab asks of the window.
#[derive(Debug, Clone)]
pub(crate) enum ContainersEvent {
    /// Say this at the foot for a moment.
    Say(String),
    /// Ask this question over the window (the app's own confirmation).
    Ask(Box<doze_desk::act::Dialog>),
}

/// A container page's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PageTab {
    /// Reach it, the state card, Vitals, What it said.
    #[default]
    Overview,
    /// The log the engine keeps (read without waking it).
    Logs,
    /// What to type in a terminal: the app has no terminal of its own.
    Shell,
    /// The engine's view of it, whole.
    Inspect,
}

impl PageTab {
    pub(crate) const ALL: [PageTab; 4] = [
        PageTab::Overview,
        PageTab::Logs,
        PageTab::Shell,
        PageTab::Inspect,
    ];

    pub(crate) const fn title(self) -> &'static str {
        match self {
            PageTab::Overview => "Overview",
            PageTab::Logs => "Logs",
            PageTab::Shell => "Shell",
            PageTab::Inspect => "Inspect",
        }
    }

    /// The tab a shot names (`--tab logs`).
    #[cfg(feature = "capture")]
    pub(crate) fn parse(s: &str) -> Option<PageTab> {
        PageTab::ALL
            .into_iter()
            .find(|t| t.title().eq_ignore_ascii_case(s))
    }
}

/// What the page shows, as models: compared on each look, so an idle tab draws nothing.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Shown {
    List(ListPage),
    Page(Box<ContainerPage>),
    Images(ImagesPage),
    Volumes(String, Vec<VolumeLine>),
    Engine(Option<Box<EnginePage>>),
}

/// The Containers tab.
pub(crate) struct ContainersView {
    hub: Hub,
    pub(crate) pane: Pane,
    /// The container whose page is open.
    pub(crate) open: Option<String>,
    pub(crate) tab: PageTab,
    /// Stopped containers shown too.
    pub(crate) all: bool,
    pub(crate) side: Vec<SideItem>,
    pub(crate) shown: Shown,
    /// The engine as last read (the Inspect tab shows a container's view whole).
    pub(crate) state: EngineState,
    pub(crate) docker: Option<DockerCard>,
    /// What "Run the checks" or "Engine log" said, and the one running.
    pub(crate) said: Option<Said>,
    pub(crate) running: Option<Tool>,
    /// The open container's kept log: whose, and its last lines (an error in words when it could not be read).
    pub(crate) log: Option<(String, Result<Vec<String>, String>)>,
    /// Containers to remove once the Undo bar has gone, and which round of it this is.
    pub(crate) pending: Option<(u64, Vec<String>)>,
    /// The Logs tab's find box (made when the tab first shows), its level filter and its lines.
    pub(crate) logs: logs::LogPane,
    /// The open container's live tiles and the peaks they are said against.
    pub(crate) live: Vec<doze_desk::containers::live::Tile>,
    peaks: doze_desk::containers::live::Peaks,
    /// The engine's corner at the foot of the side list.
    pub(crate) vitals: doze_desk::containers::vitals::Vitals,
    /// The list's Filter box (made when the list first shows), what is typed in it, and the row the keys are on.
    pub(crate) filter: Option<gpui::Entity<gpui_component::input::InputState>>,
    pub(crate) query: String,
    pub(crate) selected: Option<String>,
    pub(crate) focus: FocusHandle,
}

impl EventEmitter<ContainersEvent> for ContainersView {}

impl Focusable for ContainersView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl ContainersView {
    pub(crate) fn new(hub: Hub, cx: &mut Context<Self>) -> ContainersView {
        let mut v = ContainersView {
            hub,
            pane: Pane::Containers,
            open: None,
            tab: PageTab::Overview,
            all: false,
            side: Vec::new(),
            shown: Shown::List(ListPage::default()),
            state: EngineState::default(),
            docker: None,
            said: None,
            running: None,
            log: None,
            pending: None,
            logs: logs::LogPane::default(),
            live: Vec::new(),
            peaks: doze_desk::containers::live::Peaks::default(),
            vitals: doze_desk::containers::vitals::of(&EngineState::default(), 0),
            filter: None,
            query: String::new(),
            selected: None,
            focus: cx.focus_handle(),
        };
        v.refresh(cx);
        v
    }

    fn model(&self) -> Shown {
        let (e, now) = (&self.state, self.hub.now_ms());
        if let Some(name) = &self.open
            // Read only while a page is open: whether a doze program holds the front door, so its name needs no port.
            && let Some(p) = words::container_page(
                e,
                name,
                now,
                doze_desk::machine_names::front_door_port(self.hub.home()).is_some(),
            )
        {
            return Shown::Page(Box::new(p));
        }
        match self.pane {
            Pane::Containers => {
                let mut p = words::containers(e, self.all, now);
                let gone = self.removing();
                for g in &mut p.groups {
                    g.rows.retain(|r| !gone.contains(&r.name));
                }
                p.groups.retain(|g| !g.rows.is_empty());
                Shown::List(doze_desk::containers::filter::filtered(&p, &self.query))
            }
            Pane::Images => Shown::Images(words::images(e, now)),
            Pane::Volumes => {
                let (summary, rows) = words::volumes(e);
                Shown::Volumes(summary, rows)
            }
            Pane::Engine => Shown::Engine(words::engine(e, now).map(Box::new)),
        }
    }

    /// Reads the engine again; redraws only when what the page shows changed.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        let state = self.hub.engine();
        let side = words::side(&state);
        let changed = state != self.state;
        self.state = state;
        let live = match self.open.clone() {
            Some(name) => {
                self.peaks.observe(&self.state, &name);
                doze_desk::containers::live::tiles(&self.state, &name, &self.peaks)
            }
            None => Vec::new(),
        };
        let moved = live != self.live;
        self.live = live;
        let shown = self.model();
        let vitals = doze_desk::containers::vitals::of(&self.state, self.hub.now_ms());
        let corner = vitals != self.vitals;
        self.vitals = vitals;
        if changed || moved || corner || shown != self.shown || side != self.side {
            self.shown = shown;
            self.side = side;
            cx.notify();
        }
    }

    /// The tab was opened: a hint to the engine that it may be needed soon (the one thing that may wake it), and
    /// the facts the page shows that are not the engine's (Docker's side, a log).
    pub(crate) fn entered(&mut self, cx: &mut Context<Self>) {
        self.hub.engine_hint();
        self.refresh(cx);
        self.fetch(cx);
    }

    /// Shows `pane` (and closes a container's page).
    pub(crate) fn show(&mut self, pane: Pane, cx: &mut Context<Self>) {
        self.pane = pane;
        self.open = None;
        self.refresh(cx);
        self.fetch(cx);
        cx.notify();
    }

    /// Opens the page of the container `name` at `tab`.
    pub(crate) fn open(&mut self, name: &str, tab: PageTab, cx: &mut Context<Self>) {
        self.pane = Pane::Containers;
        self.open = Some(name.to_owned());
        // Back on the list, the keys are where the person left.
        self.selected = Some(name.to_owned());
        self.tab = tab;
        self.refresh(cx);
        self.fetch(cx);
        cx.notify();
    }

    pub(crate) fn set_tab(&mut self, tab: PageTab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.fetch(cx);
        cx.notify();
    }

    pub(crate) fn say(&mut self, words: impl Into<String>, cx: &mut Context<Self>) {
        cx.emit(ContainersEvent::Say(words.into()));
    }

    /// What the page needs that the engine's events do not bring: Docker's side on the Engine page, the open
    /// container's log. Each is read once per visit, off the UI thread.
    fn fetch(&mut self, cx: &mut Context<Self>) {
        if self.pane == Pane::Engine && self.docker.is_none() {
            let hub = self.hub.clone();
            cx.spawn(async move |this, cx| {
                let card = cx
                    .background_executor()
                    .spawn(async move { hub.docker_card() })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    v.docker = Some(card);
                    cx.notify();
                });
            })
            .detach();
        }
        let Some(name) = self.open.clone() else {
            return;
        };
        if self.log.as_ref().is_some_and(|(n, _)| *n == name) {
            return;
        }
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let who = name.clone();
            let lines = cx
                .background_executor()
                .spawn(async move { hub.container_log(&who, 200) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.log = Some((name, lines));
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks the engine for `ask` on `target` (`force`: the person said yes to what it stops), off the UI thread; a
    /// doze stack's Sleep and Wake go to its stack's daemon instead ([`routed`]).
    pub(crate) fn ask(&mut self, ask: Ask, target: &str, force: bool, cx: &mut Context<Self>) {
        if routed::to_stack(&self.hub, ask, target, cx) {
            return;
        }
        let (hub, target) = (self.hub.clone(), target.to_owned());
        cx.spawn(async move |this, cx| {
            let asked = cx
                .background_executor()
                .spawn(async move { hub.engine_ask(ask, &target, force) })
                .await;
            let _ = this.update(cx, |v, cx| match asked {
                Err(why) => v.say(why, cx),
                // A container started from the app: the moment the board offers the default-Docker question, once.
                Ok(()) if ask == Ask::Start => v.offer_default_once(cx),
                Ok(()) => {}
            });
        })
        .detach();
        cx.notify();
    }

    /// Runs "Run the checks" or "Engine log" through the commands' library, off the UI thread.
    pub(crate) fn run_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        self.running = Some(tool);
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let said = cx
                .background_executor()
                .spawn(async move { hub.engine_tool(tool, crate::VERSION.trim_start_matches('v')) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.running = None;
                v.after_default(&said, cx);
                v.said = Some(said);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// ⌘[ (Back): a container's page back to the list, the selection kept on it; anywhere else, the window's own
    /// history.
    fn step_back(&mut self, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            self.refresh(cx);
            cx.notify();
        } else {
            cx.propagate();
        }
    }

    /// Esc: a question first, then a container's page back to the list, then the list's filter.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.said.take().is_some() || self.open.take().is_some() {
            self.refresh(cx);
            cx.notify();
        } else {
            self.clear_filter(window, cx);
        }
    }
}

impl Render for ContainersView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // On a container's Logs tab only the lines scroll (in their card), never the page.
        let logs_tab = self.tab == PageTab::Logs && self.open.is_some();
        if logs_tab {
            self.ready_logs(window, cx);
        }
        let listing = matches!(self.shown, Shown::List(_)) && self.open.is_none();
        let paged = match &self.shown {
            Shown::Page(p) if self.open.is_some() => Some((
                p.page.verbs.contains(&Verb::Sleep),
                p.page.verbs.contains(&Verb::TurnOn),
            )),
            _ => None,
        };
        if listing {
            self.ensure_filter(window, cx);
        }
        let filter_on = self
            .filter
            .as_ref()
            .is_some_and(|f| f.read(cx).focus_handle(cx).is_focused(window));
        let t = tokens(cx);
        let body = match self.shown.clone() {
            Shown::List(p) => list::page(&t, self, &p, filter_on, cx).into_any_element(),
            Shown::Page(p) => page::page(&t, self, &p, cx).into_any_element(),
            Shown::Images(p) => shelf::images(&t, &p, cx).into_any_element(),
            Shown::Volumes(s, rows) => shelf::volumes(&t, &s, &rows, cx).into_any_element(),
            Shown::Engine(p) => engine::page(&t, self, p.as_deref(), cx).into_any_element(),
        };
        div()
            .id("containers")
            .key_context("Containers")
            .track_focus(&self.focus)
            .flex()
            .size_full()
            .min_h_0()
            .on_action(cx.listener(|v, _: &CloseOverlay, window, cx| v.back(window, cx)))
            .on_action(cx.listener(|v, _: &Back, _, cx| v.step_back(cx)))
            .on_action(cx.listener(|v, _: &SleepIt, _, cx| v.sleep_selected(cx)))
            .on_action(cx.listener(|v, _: &MoveUp, _, cx| v.step(-1, cx)))
            .on_action(cx.listener(|v, _: &MoveDown, _, cx| v.step(1, cx)))
            .on_action(cx.listener(|v, _: &FilterRows, window, cx| v.focus_filter(window, cx)))
            .on_action(cx.listener(|v, _: &OpenService, _, cx| v.open_selected(cx)))
            .on_action(cx.listener(|v, _: &ToggleService, _, cx| v.toggle_selected(cx)))
            .on_action(cx.listener(|v, _: &RowLogs, _, cx| v.logs_selected(cx)))
            .on_action(cx.listener(|v, _: &CopyAddress, _, cx| v.copy_selected(cx)))
            .child(parts::side(&t, self, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id("containers-body")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .when(!logs_tab, |d| d.overflow_y_scroll())
                            .px(px(32.))
                            .py(px(24.))
                            .gap(px(14.))
                            .children(undo::bar(&t, self, cx))
                            .child(body),
                    )
                    .when(listing, |d| d.child(keys::keys(&t)))
                    .when_some(paged, |d, (sleeps, on)| {
                        d.child(keys::page_keys(&t, sleeps, on))
                    }),
            )
    }
}
