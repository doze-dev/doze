//! The window's root: the title bar (Home and a tab per stack), the page shown (the Library, a stack's page in one of
//! its four views, or a page inside a stack: an instance's page or All logs), a line at the foot for a moment, and
//! the overlays over it all. It reads the hub: a batch that touches what is shown re-reads it, and a page re-renders
//! only when what it shows changed (the views are `PartialEq`), which is what keeps an idle window at zero redraws.

mod acting;
mod admin;
pub(crate) mod attention;
pub(crate) mod attn;
mod clock;
#[cfg(all(test, feature = "capture"))]
mod console_value_tests;
mod containers;
#[cfg(all(test, feature = "capture"))]
mod containers_tests;
#[cfg(all(test, feature = "capture", unix))]
mod ct_page_tests;
#[cfg(all(test, feature = "capture", unix))]
mod ct_remove_tests;
#[cfg(all(test, feature = "capture", unix))]
mod cut_tests;
#[cfg(all(test, feature = "capture"))]
mod dead_disk_tests;
#[cfg(all(test, feature = "capture"))]
mod favourites_tests;
mod first_run;
#[cfg(all(test, feature = "capture"))]
mod first_start_tests;
mod frame;
#[cfg(all(test, feature = "capture"))]
mod help_tests;
mod history;
#[cfg(all(test, feature = "capture"))]
mod home_tests;
#[cfg(all(test, feature = "capture"))]
mod idle_tests;
mod inside;
#[cfg(all(test, feature = "capture"))]
mod live_tests;
#[cfg(all(test, feature = "capture"))]
mod logs_hit_tests;
#[cfg(all(test, feature = "capture"))]
mod logs_pass_tests;
#[cfg(all(test, feature = "capture"))]
mod logs_sticky_tests;
mod nav;
mod needs;
mod ops;
mod pages;
#[cfg(all(test, feature = "capture"))]
mod pages_tests;
mod pick;
#[cfg(all(test, feature = "capture"))]
mod reopen_tests;
#[cfg(all(test, feature = "capture"))]
mod shared_tests;
mod status;
mod tasks;
#[cfg(all(test, feature = "capture"))]
mod tests;
mod titlebar;
mod wire;

use doze_desk::{Batch, Hub, StackKey};
use gpui::{
    AppContext as _, Context, Entity, ExternalPaths, FocusHandle, Focusable, IntoElement, Render,
    SharedString, Window, div, prelude::*, px,
};

use crate::actions::{
    AllLogs, CloseOverlay, CloseWindow, Confirm, CycleDensity, CycleMode, GoHome, MoveDown, MoveUp,
    Quit,
};
use crate::facts::{self, Facts};
use crate::library::{LibraryEvent, LibraryView};
use crate::map::{MapEvent, MapView};
use crate::overlays::Overlay;
use crate::overview::{OverviewEvent, OverviewView};
use crate::theme::{tokens, ty};
use crate::widgets::UI_FAMILY;

pub(crate) use nav::{Screen, Tab};

/// The root view.
pub(crate) struct Root {
    hub: Hub,
    pub(crate) screen: Screen,
    pub(crate) library: Entity<LibraryView>,
    /// The Containers tab.
    pub(crate) containers: Entity<crate::containers::ContainersView>,
    pub(crate) overview: Entity<OverviewView>,
    /// The stack page's Map (the overview's own), for links and shots that select a card.
    pub(crate) map: Entity<MapView>,
    /// The title bar's stack tabs: every running stack, and the stopped ones opened this session.
    pub(crate) tabs: Vec<Tab>,
    opened: Vec<StackKey>,
    /// Running stacks whose tab was closed; a tab comes back when its stack is opened again.
    hidden: Vec<StackKey>,
    overlay: Option<Overlay>,
    /// The page inside a stack while [`Screen::Instance`] or [`Screen::Logs`] shows: the view the screen names.
    inside: Option<inside::Inside>,
    /// Acting: dialogs, sheets, toasts, stack actions.
    pub(crate) acts: Entity<crate::act::Acts>,
    toasts: Entity<crate::overlays::toasts::ToastsView>,
    /// The page of a folder with no doze.hcl, while [`Screen::Empty`] shows.
    pub(crate) empty: Option<Entity<crate::empty::EmptyView>>,
    focus: FocusHandle,
    /// Needs you: the list, the alerts, what happened while the window was closed.
    pub(crate) attn: attn::Attn,
    /// The way back and forward.
    hist: history::History,
    /// Reads what is shown again while it counts down (see `clock`).
    clock: clock::Clock,
    /// Each task's last record, to say how a run went (see `tasks`).
    tasks: tasks::Tasks,
    /// Settings.
    pub(crate) pages: pages::Pages,
    /// The sidebar and foot the root drew beside a page inside a stack (see `inside::chrome`).
    chrome: Option<(Vec<doze_desk::page::side::Side>, String)>,
    /// The status line at the foot of every page.
    status: status::Status,
}

impl Root {
    /// The window's root, on the stack `first` when there is one (a fixture's, a link's), else on the Library.
    pub(crate) fn new(
        hub: Hub,
        first: Option<StackKey>,
        mode: facts::Mode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let acts = crate::act::ensure(&hub, &mode, cx);
        let fixture = matches!(mode, facts::Mode::Fixture);
        let toasts = cx.new(|cx| crate::overlays::toasts::ToastsView::new(acts.clone(), cx));
        let facts = cx.new(|_| Facts::new(mode));
        let library = cx.new(|cx| LibraryView::new(hub.clone(), facts.clone(), cx));
        let containers = Root::containers_view(&hub, window, cx);
        Root::hear_facts(&facts, cx);
        cx.observe(&acts, |this: &mut Root, _, cx| this.acting_moved(cx))
            .detach();
        let attn = attn::Attn::new(facts.clone());
        let overview = cx.new(|cx| OverviewView::new(hub.clone(), facts.clone(), window, cx));
        cx.subscribe_in(
            &library,
            window,
            |this, _, ev: &LibraryEvent, window, cx| match ev {
                LibraryEvent::Open(k) => this.go(Screen::Stack(k.clone()), window, cx),
                LibraryEvent::Say(s) => this.say(s.clone(), cx),
                LibraryEvent::Door(d) => this.go_door(*d, window, cx),
                LibraryEvent::FirstRun(a) => this.first_act(*a, window, cx),
                LibraryEvent::Fix(it, f) => this.fix_item(it, f, window, cx),
            },
        )
        .detach();
        cx.subscribe_in(
            &overview,
            window,
            |this, _, ev: &OverviewEvent, window, cx| match ev {
                OverviewEvent::Say(s) => this.say(s.clone(), cx),
                OverviewEvent::Open(n, tab) => {
                    this.open_instance(n, window, cx);
                    this.open_tab(*tab, window, cx);
                }
            },
        )
        .detach();
        let map = Root::hear_map(&overview, window, cx);
        let mut root = Root {
            hub,
            screen: Screen::Library,
            library,
            containers,
            overview,
            map,
            tabs: Vec::new(),
            opened: Vec::new(),
            hidden: Root::closed_tabs(),
            overlay: None,
            inside: None,
            acts: acts.clone(),
            toasts,
            empty: None,
            focus: cx.focus_handle(),
            attn,
            hist: history::History::default(),
            clock: clock::Clock::default(),
            tasks: tasks::Tasks::default(),
            pages: pages::Pages::new(facts.clone(), fixture),
            chrome: None,
            status: status::Status::default(),
        };
        root.rebuild_attention(cx);
        root.status_tick(cx);
        root.follow_use(window, cx);
        root.hear(&acts, window, cx);
        // A fixture or a link names the stack; else the page the window last showed, when Settings › General's
        // "Reopen the page I had" is on (Go: reopen where I was).
        let screen = match first {
            Some(k) => Screen::Stack(k),
            None => root.reopened(),
        };
        root.open_first(screen, window, cx);
        root
    }

    /// The stack page's Map: a card opened opens its instance.
    fn hear_map(
        overview: &Entity<OverviewView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MapView> {
        let map = overview.read(cx).map.clone();
        cx.subscribe_in(&map, window, |this, _, ev: &MapEvent, window, cx| {
            if let MapEvent::Open(name) = ev {
                this.open_instance(name, window, cx);
            }
        })
        .detach();
        map
    }

    /// A batch taken in (see `clock` for when): re-read what is shown if the batch touches it, and the window's own
    /// books (the tabs, the tasks' results, Needs you, the status line) unless the batch is only what a stack printed.
    pub(crate) fn apply_now(&mut self, batch: &Batch, cx: &mut Context<Self>) {
        // What changed in a shared container changed on the page of every stack that uses it.
        let batch = &self.hub.spread(batch);
        #[cfg(test)]
        TAKEN.with(|t| t.set(t.get() + 1));
        let books = !only_output(batch);
        if books {
            self.keep_books(cx);
        }
        match &self.screen {
            Screen::Library => {
                if !batch.hub.is_empty() || !batch.stacks.is_empty() {
                    self.library.update(cx, |l, cx| l.refresh(cx));
                }
            }
            Screen::Containers => self.apply_containers_door(batch, cx),
            Screen::Empty(_) => {}
            Screen::Settings => self.apply_pages(batch, cx),
            Screen::Stack(k) => {
                if !batch.parts(k).is_empty() || !batch.hub.is_empty() {
                    self.overview.update(cx, |o, cx| o.refresh(cx));
                }
            }
            Screen::Instance(k, _) | Screen::Logs(k) => {
                if !batch.parts(k).is_empty() {
                    self.apply_inside(batch, cx);
                    self.chrome(cx);
                }
            }
        }
        if books {
            self.machine_tick(batch, cx);
        }
        self.wind(cx);
    }

    /// What the window keeps of every stack whatever page shows: the tabs, how each task went, Needs you. Each reads
    /// every stack's view, so it runs for a batch that may have changed one of them and not for one that cannot.
    fn keep_books(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        BOOKS.with(|b| b.set(b.get() + 1));
        self.refresh_tabs(cx);
        self.report_tasks(cx);
        self.rebuild_attention(cx);
    }

    /// Reads what is shown again, its words as the window is looked at (`clock`); redraws only what changed.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.timed(cx, Self::refresh_shown);
    }

    pub(super) fn refresh_shown(&mut self, cx: &mut Context<Self>) {
        self.refresh_tabs(cx);
        self.status_tick(cx);
        match &self.screen {
            Screen::Library => self.library.update(cx, |l, cx| l.refresh(cx)),
            Screen::Empty(_) => cx.notify(),
            Screen::Containers => self.refresh_containers_door(cx),
            // Settings reads the hub itself; the root draws nothing of its own from it there.
            Screen::Settings => {}
            Screen::Stack(_) => self.overview.update(cx, |o, cx| o.refresh(cx)),
            Screen::Instance(..) | Screen::Logs(_) => self.chrome(cx),
        }
    }

    /// The stack shown, if a stack's page (or a page inside it) is.
    pub(crate) fn key(&self) -> Option<&StackKey> {
        self.screen.key()
    }

    /// Shows the stack named `name`, and selects the card `show` on its Map.
    pub(crate) fn show(
        &mut self,
        name: &str,
        show: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(v) = self.hub.stacks().into_iter().find(|s| s.name == name) else {
            return false;
        };
        crate::prefs::note_dir(&v.dir);
        self.go(Screen::Stack(v.key), window, cx);
        if let Some(card) = show {
            self.select(card, cx);
        }
        true
    }

    /// Shows the stack `key`.
    pub(crate) fn show_key(&mut self, key: StackKey, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(st) = self.hub.stack(&key) {
            crate::prefs::note_dir(&st.dir);
        }
        self.go(Screen::Stack(key), window, cx);
    }

    /// Selects the card `name` on the Map, centred.
    pub(crate) fn select(&mut self, name: &str, cx: &mut Context<Self>) {
        let found = self.map.update(cx, |m, cx| {
            let id = m.card_named(name);
            if let Some(id) = id {
                m.jump_to(id, cx);
            }
            id.is_some()
        });
        self.overview.update(cx, |o, cx| o.select(name, cx));
        if !found {
            self.say(format!("{name} is not on this stack's map."), cx);
        }
    }

    /// The stack doze runs from `dir`, and the instance `show` on it: its page, as Go's `OpenAt` (the card selected when
    /// the stack has no such instance).
    pub(crate) fn open_dir(
        &mut self,
        dir: &std::path::Path,
        show: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stacks = self.hub.stacks();
        let known = |d: &std::path::Path| {
            let at = stacks.iter().find(|s| std::path::Path::new(&s.dir) == d);
            at.map(|s| s.key.clone())
        };
        // Its folder, or a file in it.
        match known(dir).or_else(|| dir.parent().and_then(known)) {
            Some(key) => self.open_stack(key, show, window, cx),
            None => self.open_new(dir, show, window, cx),
        }
    }

    /// The page of the stack `key`, and the instance `show` on it.
    pub(super) fn open_stack(
        &mut self,
        key: StackKey,
        show: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(st) = self.hub.stack(&key) {
            crate::prefs::note_dir(&st.dir);
        }
        self.go(Screen::Stack(key), window, cx);
        if let Some(name) = show {
            self.open_or_select(name, window, cx);
        }
    }

    /// The instance `name` of the stack shown: its page when the stack has it, else the card, selected (which says it
    /// is not there).
    pub(crate) fn open_or_select(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has = self
            .key()
            .and_then(|k| self.hub.stack(k))
            .is_some_and(|s| s.instance(name).is_some());
        if has {
            self.open_instance(name, window, cx);
        } else {
            self.select(name, cx);
        }
    }

    /// Says something: a toast, kept among the recent lines.
    pub(crate) fn say(&mut self, words: impl Into<SharedString>, cx: &mut Context<Self>) {
        let text = words.into().to_string();
        self.acts.update(cx, |a, cx| a.say(text, false, cx));
    }

    /// A folder (or a file in it, a doze.hcl) dropped on the window: its stack, if doze runs one there.
    fn dropped(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = paths.paths().first() {
            self.open_dir(&p.clone(), None, window, cx);
        }
    }
}

/// Whether `batch` carries only what a stack printed: lines for its log ring or a console's stream. A watched stack
/// that prints sends up to sixty such batches a second, and none of them changes a tab, a task's result, Needs you
/// or the status line; the page that shows the lines reads them itself.
fn only_output(batch: &Batch) -> bool {
    let output = doze_desk::Parts::LOGS.union(doze_desk::Parts::CONSOLE);
    batch.hub.is_empty() && batch.stacks.values().all(|p| p.without(output).is_empty())
}

#[cfg(test)]
thread_local! {
    /// How many batches had the window's books kept for them, for the idle tests.
    pub(crate) static BOOKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// How many batches (a glanced window's are merged) were taken in, for the idle tests.
    pub(crate) static TAKEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// How many times every stack was hashed for a window glanced at, for the idle tests.
    pub(crate) static SIGNED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// How many times the window was drawn (the root renders once a frame), for the idle tests.
    pub(crate) static RENDERS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

impl Focusable for Root {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "fixtures")]
        crate::driver::frame();
        #[cfg(test)]
        RENDERS.with(|r| r.set(r.get() + 1));
        // A window glanced at draws each change in one frame: no entrance runs on it (see `clock`).
        let glanced = attention::mode(cx.background_executor().now()) == attention::Mode::Glance;
        crate::motion::set_reduced(cx.reduce_motion() || glanced);
        crate::motion::set_still(glanced);
        crate::motion::frame();
        self.follow_system(window, cx);
        let t = tokens(cx);
        let page = match &self.screen {
            Screen::Library | Screen::Containers => self.library.clone().into_any_element(),
            Screen::Empty(_) => self
                .empty
                .clone()
                .map_or_else(|| div().into_any_element(), IntoElement::into_any_element),
            Screen::Stack(_) => self.overview.clone().into_any_element(),
            Screen::Instance(..) | Screen::Logs(_) => self
                .inside_el(&t, cx)
                .unwrap_or_else(|| div().into_any_element()),
            Screen::Settings => self.pages_el().unwrap_or_else(|| div().into_any_element()),
        };
        let page = div()
            .key_context("Page")
            .flex()
            .flex_col()
            .size_full()
            .child(titlebar::titlebar(&t, self, frame::is_ours(window), cx))
            .children(self.away_el(cx))
            .child(div().flex().flex_1().min_h_0().child(page))
            .child(self.status_el(f32::from(window.viewport_size().width), cx));
        div()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Root")
            .bg(t.bg)
            .text_color(t.text)
            .text_size(px(ty::BASE))
            .line_height(px(ty::LH))
            .font_family(UI_FAMILY)
            .on_action(cx.listener(Self::on_palette))
            .on_action(cx.listener(Self::on_help))
            .on_action(cx.listener(Self::on_bell))
            .map(|d| self.on_history(d, cx))
            .on_action(cx.listener(|this, _: &CloseOverlay, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &GoHome, window, cx| this.go_home(window, cx)))
            .on_action(cx.listener(|this, _: &CycleMode, window, cx| this.cycle_mode(window, cx)))
            .on_action(cx.listener(|this, _: &CycleDensity, _, cx| this.cycle_density(cx)))
            .on_action(cx.listener(|this, _: &AllLogs, window, cx| this.open_logs(window, cx)))
            .on_action(cx.listener(|_, _: &CloseWindow, window, _| window.remove_window()))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
            .map(|d| self.on_acting(d, cx))
            .map(|d| self.on_pages(d, cx))
            .map(|d| Self::on_doors(d, cx))
            .on_action(cx.listener(|this, _: &MoveDown, _, cx| this.palette_step(1, cx)))
            .on_action(cx.listener(|this, _: &MoveUp, _, cx| this.palette_step(-1, cx)))
            .on_action(cx.listener(|this, _: &Confirm, window, cx| this.palette_choose(window, cx)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.dropped(paths, window, cx)
            }))
            .child(self.touches(cx))
            .child(page)
            .child(self.foot_column(cx))
            .children(self.overlay_el(cx))
            .children(frame::edges(window))
    }
}
