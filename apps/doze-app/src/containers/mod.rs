//! The Containers tab: its side list (Containers, Images, Volumes, Engine), the
//! containers by group as the stack List view's rows, one container's page with a service page's cards, the images
//! and volumes, and the engine's page. Every word is doze-desk's (`doze_desk::containers`, from
//! `doze-containers-view`); this keeps only where the person is and what a button is doing.
//!
//! Looking wakes nothing: the pages read what the hub folded. A switch, a page's button or the engine's Sleep and
//! Wake are one engine operation each, asked off the UI thread; what changed arrives as the engine's events.

mod corner;
mod default;
mod details;
mod engine;
mod fetch;
mod files;
mod keys;
pub(crate) mod list;
mod list_head;
mod logs;
mod overview;
mod page;
mod parts;
mod pending;
mod project;
mod read_again;
pub(crate) mod routed;
pub(crate) mod row_menu;
mod settings;
mod shared;
mod shared_page;
mod shelf;
mod shell;
mod undo;
mod why;

use doze_containers_view::page::Verb;
use doze_containers_view::shelf::VolumeLine;
use doze_desk::Hub;
use doze_desk::containers::last_word;
use doze_desk::containers::order::{Sort, Status};
use doze_desk::containers::tools::{DockerCard, Said, Tool};
use doze_desk::containers::{
    self as words, ContainerPage, EnginePage, EngineState, ImagesPage, ListPage, Pane, SideItem,
};
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, IntoElement, Render, Window, div,
    prelude::*, px,
};

use crate::actions::{Back, CloseOverlay, SleepIt};
use crate::theme::tokens;

/// The page's padding above and below what it shows (and so what the list's fold floor leaves out).
pub(super) const BODY_PAD_Y: f32 = 24.;

/// What the tab asks of the window.
#[derive(Debug, Clone)]
pub(crate) enum ContainersEvent {
    /// Say this at the foot for a moment.
    Say(String),
    /// Say at the foot that something failed, and why.
    Fail(String),
    /// Ask this question over the window (the app's own confirmation).
    Ask(Box<doze_desk::act::Dialog>),
    /// Open this stack's page (one that uses a shared container).
    Stack(doze_desk::StackKey),
    /// Open the sheet that changes this setting of the engine (its row's label) over the window.
    Setting(&'static str),
}

/// A container page's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PageTab {
    /// Its live charts, Reach it, How it runs, the state card, What it said.
    #[default]
    Overview,
    /// The log the engine keeps (read without waking it).
    Logs,
    /// Its folders and files, read from the container itself; view-only.
    Files,
    /// A terminal into the container (one session while its page is open).
    Shell,
    /// The engine's view of it, whole.
    Inspect,
    /// What happened to it: a shared container's page alone.
    Activity,
}

impl PageTab {
    pub(crate) const ALL: [PageTab; 5] = [
        PageTab::Overview,
        PageTab::Logs,
        PageTab::Files,
        PageTab::Shell,
        PageTab::Inspect,
    ];

    pub(crate) const fn title(self) -> &'static str {
        match self {
            PageTab::Overview => "Overview",
            PageTab::Logs => "Logs",
            PageTab::Files => "Files",
            PageTab::Shell => "Shell",
            PageTab::Inspect => "Inspect",
            PageTab::Activity => "Activity",
        }
    }

    /// The tab a shot or the bench names (`--tab logs`).
    pub(crate) fn parse(s: &str) -> Option<PageTab> {
        PageTab::ALL
            .into_iter()
            .chain([PageTab::Activity])
            .find(|t| t.title().eq_ignore_ascii_case(s))
    }
}

/// What the page shows, as models: compared on each look, so an idle tab draws nothing.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Shown {
    List(ListPage),
    Page(Box<ContainerPage>),
    /// The page of a container several stacks share.
    Shared(Box<shared::SharedShown>),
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
    pub(crate) side: Vec<SideItem>,
    pub(crate) shown: Shown,
    /// The engine as last read (the Inspect tab shows a container's view whole).
    pub(crate) state: EngineState,
    /// The containers several stacks share, as doze's own daemon and those stacks last said, and what was asked of
    /// them and is not answered yet.
    pub(crate) shared: Vec<doze_desk::shared::Shared>,
    pub(crate) shared_acts: Vec<shared::Doing>,
    pub(crate) docker: Option<DockerCard>,
    /// A read of the engine's settings is in flight (`settings`), and whether another was asked for meanwhile.
    pub(crate) reading_settings: Option<bool>,
    /// A size's slider under the pointer, or let go and not answered by the engine yet (`settings`).
    pub(crate) sliding: Option<settings::Sliding>,
    /// What "Run the checks" or "Engine log" said, and the one running.
    pub(crate) said: Option<Said>,
    pub(crate) running: Option<Tool>,
    /// A clean-up the person asked for is in flight (its button says so).
    pub(crate) cleaning: bool,
    /// The open container's kept log: whose, and its last lines (an error in words when it could not be read).
    pub(crate) log: Option<(String, doze_desk::containers::logs::LogRead)>,
    /// Whose log is read now, and the wait until the page says so (`None`: it is over).
    pub(crate) reading_log: Option<(String, Option<gpui::Task<()>>)>,
    /// The last lines read of each container that stopped, for why it did (`why`).
    pub(crate) tails: doze_desk::containers::why::Tails,
    /// Containers to remove once the Undo bar has gone.
    pub(crate) pending: Option<undo::Leaving>,
    /// What the person asked of a container or a project that the engine has not shown done (its button and row
    /// say `stopping…` meanwhile): kept beside the engine's fold, never in it.
    pub(crate) acts: doze_desk::containers::pending::Pending,
    /// The groups folded to their heads, by key; and while one is, the least height the list keeps so that folding
    /// near its end does not pull the head from under the pointer.
    pub(crate) folded: std::collections::BTreeSet<String>,
    pub(crate) fold_floor: Option<f32>,
    /// The page's scroll, read when a group folds.
    pub(crate) scroll: gpui::ScrollHandle,
    /// The Logs tab's find box (made when the tab first shows), its level filter and its lines.
    pub(crate) logs: logs::LogPane,
    /// The Files tab: whose files, the folder shown, the file picked.
    pub(crate) files: files::FilesPane,
    /// The Shell tab: its session, its screen.
    pub(crate) shell: shell::ShellPane,
    /// The open container's live charts (`doze_desk::containers::live`), and whose secrets are shown.
    pub(crate) charts: Vec<(&'static str, doze_desk::page::parts::Chart)>,
    pub(crate) revealed: Option<String>,
    /// The list as the person arranged it: its status filter, its order, the row whose ⋯ menu or ports are open.
    pub(crate) arranged: (Option<Status>, Sort),
    pub(crate) menu: Option<(String, row_menu::Pop)>,
    /// The window is wide enough for every column of the list (`list::WIDE`).
    pub(crate) wide: bool,
    /// It is wide enough for the address too (`list::ADDRESSED`).
    pub(crate) addressed: bool,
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
            side: Vec::new(),
            shown: Shown::List(ListPage::default()),
            state: EngineState::default(),
            shared: Vec::new(),
            shared_acts: Vec::new(),
            docker: None,
            reading_settings: None,
            sliding: None,
            said: None,
            running: None,
            cleaning: false,
            log: None,
            reading_log: None,
            tails: Default::default(),
            pending: None,
            acts: Default::default(),
            folded: Default::default(),
            fold_floor: None,
            scroll: gpui::ScrollHandle::new(),
            logs: logs::LogPane::default(),
            files: files::FilesPane::default(),
            shell: shell::ShellPane::default(),
            charts: Vec::new(),
            revealed: None,
            arranged: (None, Sort::default()),
            menu: None,
            wide: true,
            addressed: true,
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
        if let Some(s) = self.open.as_deref().and_then(|o| self.shared_model(o)) {
            return Shown::Shared(Box::new(s));
        }
        if let Some(name) = &self.open
            && let Some(mut p) = words::container_page(e, name, now)
        {
            self.acts.mark_page(&mut p);
            last_word::page(&mut p, e);
            return Shown::Page(Box::new(p));
        }
        match self.pane {
            Pane::Containers => {
                use doze_desk::containers::order;
                // Every container, the stopped too: the list head's filter alone narrows it.
                let mut p = order::arrange(words::containers(e, true, now), e, self.arranged, now);
                let gone = self.removing();
                for g in &mut p.groups {
                    g.rows.retain(|r| !gone.contains(&r.name));
                }
                p.groups.retain(|g| !g.rows.is_empty());
                doze_desk::containers::why::mark(&mut p, e, &self.tails);
                self.acts.mark(&mut p);
                let by = (order::effective(e, self.arranged.0), self.arranged.1);
                doze_desk::shared::lead(&mut p, &self.shared, &self.state, by, self.hub.now());
                if let Some(why) = self.hub.shared_unread() {
                    doze_desk::shared::unread(&mut p, &why);
                }
                shared::marks(&mut p.groups, &self.shared_acts);
                last_word::list(&mut p, e);
                Shown::List(doze_desk::containers::filter::filtered(&p, &self.query))
            }
            Pane::Images => Shown::Images(words::images(e, now, self.cleaning)),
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
        self.read_again(&state, cx);
        why::watch(self, &state, cx);
        self.settle(&state, cx);
        self.shared = self.hub.shared();
        let side = words::side(&state);
        let changed = state != self.state;
        // The engine tells no event for its settings: read again when the engine itself changed.
        let reread = words::settings::stale(&self.state, &state);
        self.state = state;
        if changed {
            self.files_woke(cx);
        }
        if reread {
            self.read_settings(cx);
        }
        let charts = self.open.as_deref().map_or_else(Vec::new, |name| {
            doze_desk::containers::live::charts(&self.state, name, self.hub.now_ms())
        });
        let moved = charts != self.charts;
        self.charts = charts;
        let shown = self.model();
        let vitals = doze_desk::containers::vitals::of(&self.state, self.hub.now_ms());
        let corner = vitals != self.vitals;
        self.vitals = vitals;
        if changed || moved || corner || shown != self.shown || side != self.side {
            self.shown = shown;
            self.side = side;
            cx.notify();
        }
        self.shell_follow(cx);
    }

    /// The tab was opened: the facts it shows that are not the engine's (Docker's side, a log). It asks nothing that
    /// wakes the engine: looking never does.
    pub(crate) fn entered(&mut self, cx: &mut Context<Self>) {
        self.refresh(cx);
        self.fetch(cx);
    }

    /// Shows `pane` (and closes a container's page).
    pub(crate) fn show(&mut self, pane: Pane, cx: &mut Context<Self>) {
        self.pane = pane;
        self.fold_floor = None;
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
        self.shell.focus_next = tab == PageTab::Shell;
        self.shell_follow(cx);
        self.fetch(cx);
        cx.notify();
    }

    pub(crate) fn say(&mut self, words: impl Into<String>, cx: &mut Context<Self>) {
        cx.emit(ContainersEvent::Say(words.into()));
    }

    /// Says at the foot, marked as a failure, what the engine refused and why.
    pub(crate) fn fail(&mut self, words: impl Into<String>, cx: &mut Context<Self>) {
        cx.emit(ContainersEvent::Fail(words.into()));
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
        if self.menu.take().is_some() || self.said.take().is_some() || self.open.take().is_some() {
            self.refresh(cx);
            cx.notify();
        } else {
            self.clear_filter(window, cx);
        }
    }
}

impl ContainersView {
    /// On a container's page: whether it offers Sleep now and Turn on, for the keys under it.
    fn paged(&self) -> Option<(bool, bool)> {
        match &self.shown {
            Shown::Page(p) if self.open.is_some() => Some((
                p.page.verbs.contains(&Verb::Sleep),
                p.page.verbs.contains(&Verb::TurnOn),
            )),
            _ => None,
        }
    }
}

impl ContainersView {
    /// What the page shows now.
    /// Over every page here while the engine does not answer: the stack page's banner of a doze that does not.
    fn hangs_banner(
        &self,
        t: &crate::theme::Tokens,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let since =
            std::time::UNIX_EPOCH + std::time::Duration::from_millis(self.state.hangs_since?);
        Some(crate::overview::engine_banner(t, since, cx))
    }

    fn body(&mut self, window: &Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let filter_on = self
            .filter
            .as_ref()
            .is_some_and(|f| f.read(cx).focus_handle(cx).is_focused(window));
        let width = f32::from(window.viewport_size().width);
        let mut t = tokens(cx);
        if self.state.is_last_word() {
            t = t.muted();
        }
        match self.shown.clone() {
            Shown::List(p) => list::page(&t, self, &p, filter_on, cx).into_any_element(),
            Shown::Page(p) => page::page(&t, self, &p, cx).into_any_element(),
            Shown::Shared(x) => shared_page::page(&t, self, &x, width, cx).into_any_element(),
            Shown::Images(p) => shelf::images(&t, &p, self.wide, cx).into_any_element(),
            Shown::Volumes(s, rows) => {
                shelf::volumes(&t, &s, &rows, self.wide, cx).into_any_element()
            }
            Shown::Engine(p) => engine::page(&t, self, p.as_deref(), cx).into_any_element(),
        }
    }
}

impl Render for ContainersView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // On Logs, Files and Shell only the tab's card scrolls, never the page.
        let logs_tab = matches!(self.tab, PageTab::Logs | PageTab::Files | PageTab::Shell)
            && self.open.is_some();
        self.shell_focus(window, cx);
        if self.tab == PageTab::Logs && self.open.is_some() {
            self.ready_logs(window, cx);
        }
        let listing = matches!(self.shown, Shown::List(_)) && self.open.is_none();
        // The shell's keys in the bar only while its terminal is drawn (it takes them then).
        let shell_tab = self.tab == PageTab::Shell
            && self.shell.session.shown(self.shell_room()).screen
            && self.shell.focus.is_some();
        let width = window.viewport_size().width;
        self.wide = width >= px(list::WIDE);
        self.addressed = width >= px(list::ADDRESSED);
        let paged = self.paged();
        let shared_page = match &self.shown {
            Shown::Shared(x) => Some(x.clone()),
            _ => None,
        };
        if listing {
            self.ensure_filter(window, cx);
        }
        let t = tokens(cx);
        let body = self.body(window, cx);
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
            .map(|d| keys::row_actions(d, cx))
            .child(match &shared_page {
                Some(x) => shared_page::side(&t, self, x, cx).into_any_element(),
                None => parts::side(&t, self, cx).into_any_element(),
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id("containers-body")
                            .track_scroll(&self.scroll)
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .when(!logs_tab, |d| d.overflow_y_scroll())
                            .px(px(32.))
                            .py(px(BODY_PAD_Y))
                            .gap(px(14.))
                            .children(self.hangs_banner(&t, cx))
                            .children(undo::bar(&t, self, cx))
                            .child(body),
                    )
                    .when(listing, |d| d.child(keys::keys(&t)))
                    .when_some(shared_page, |d, x| {
                        d.child(keys::shared_keys(&t, &x.page.verbs))
                    })
                    .when_some(paged, |d, (sleeps, on)| {
                        d.child(keys::page_keys(&t, sleeps, on, shell_tab))
                    }),
            )
    }
}
