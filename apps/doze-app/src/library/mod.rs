//! The Library, the first tab (the Library boards; Go `pages/library.tsx`): the doze mark and name, the help strip
//! while it is useful, every stack with its figures and its switch, what other doze programs run here, the machine
//! line. Every word is doze-desk's ([`doze_desk::library`]); this keeps only what is selected and which menu is open.
//!
//! The switch, the menu and the keys act through `crate::act` (M2): a busy row says what it is doing.

mod act;
pub(crate) mod first;
mod glance;
pub(crate) mod menu;
mod page;
mod parts;
mod rows;
mod sections;

use std::path::Path;
use std::time::{Duration, Instant};

use doze_desk::library::{Hints, Library, Other, library, machine, others};
use doze_desk::{Hub, StackKey, StackView};
use gpui::{App, Context, Entity, EventEmitter, FocusHandle, Focusable};

use crate::facts::Facts;
use crate::theme::Density;

/// How often the names other programs hold are read again.
const OTHERS_EVERY: Duration = Duration::from_secs(5);

/// What the Library asks of the window.
#[derive(Debug, Clone)]
pub(crate) enum LibraryEvent {
    /// Show this stack's page.
    Open(StackKey),
    /// Show the Home or the Containers tab.
    Door(doze_desk::containers::doors::Door),
    /// Open this container's page in the Containers tab.
    Container(String),
    /// Say this at the foot for a moment.
    Say(String),
    /// A button on the first-run checklist.
    FirstRun(first::Act),
}

/// The Library page.
pub(crate) struct LibraryView {
    hub: Hub,
    facts: Entity<Facts>,
    pub(crate) lib: Library,
    /// Each row's stack, in the rows' order.
    keys: Vec<StackKey>,
    /// The selected row, by key.
    pub(crate) selected: Option<String>,
    /// The row whose ⋯ menu is open, by key.
    pub(crate) menu: Option<String>,
    pub(crate) density: Density,
    hints: Hints,
    others: (Option<Instant>, Vec<Other>),
    /// What stacks left behind, as the window's look last found it, and whether Repair has something to do here.
    pub(crate) left: usize,
    pub(crate) repairable: bool,
    pub(crate) repairing: bool,
    /// Where doze is, for the PATH part (read once).
    at: Option<doze_desk::settings::DozeAt>,
    /// The first-run checklist's steps, while it shows (the window keeps it; see `shell::first_run`).
    pub(crate) first: Vec<doze_desk::containers::first_run::Step>,
    /// The door Home shows, what the two doors say, and how many containers the engine holds (for the Stacks
    /// door's day one).
    pub(crate) door: doze_desk::containers::doors::Door,
    pub(crate) doors: doze_desk::containers::doors::Doors,
    pub(crate) held: usize,
    /// Home's Containers section (direction D).
    pub(crate) glance: doze_desk::containers::glance::Glance,
    /// The Containers screen, drawn behind the Containers tab (the window makes it and hands it over).
    pub(crate) containers: Option<Entity<crate::containers::ContainersView>>,
    pub(crate) focus: FocusHandle,
}

impl EventEmitter<LibraryEvent> for LibraryView {}

impl Focusable for LibraryView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl LibraryView {
    pub(crate) fn new(hub: Hub, facts: Entity<Facts>, cx: &mut Context<Self>) -> LibraryView {
        // A row says "starting…" once its action has run a moment, and its moon turns while everything goes to sleep:
        // both are read from acts when the row is drawn.
        if let Some(a) = crate::act::acts(cx) {
            cx.observe(&a, |_, _, cx| cx.notify()).detach();
        }
        let (dismissed, connected) = crate::prefs::hints();
        let mut v = LibraryView {
            hub,
            facts,
            lib: Library::default(),
            keys: Vec::new(),
            selected: None,
            menu: None,
            density: Density::parse(&crate::prefs::density()).unwrap_or_default(),
            hints: Hints {
                dismissed,
                connected,
            },
            others: (None, Vec::new()),
            left: 0,
            repairable: false,
            repairing: false,
            at: None,
            first: Vec::new(),
            door: doze_desk::containers::doors::Door::default(),
            doors: doze_desk::containers::doors::Doors::default(),
            held: 0,
            glance: doze_desk::containers::glance::glance(
                &doze_desk::containers::EngineState::default(),
                0,
            ),
            containers: None,
            focus: cx.focus_handle(),
        };
        v.refresh(cx);
        v
    }

    /// Whether Repair has something to do here, and the app can ask for the password (Go `repairable`).
    fn repairable_now(&mut self, live: bool, doctor: Option<doze_desk::library::Doctor>) -> bool {
        let at = self
            .at
            .get_or_insert_with(|| crate::settings::doze_at(!live))
            .clone();
        live && doze_os::privilege::admin_supported()
            && doctor.is_some_and(|d| {
                doze_desk::settings::machine::fixable(&doze_desk::settings::machine::parts(
                    &d,
                    &at,
                    crate::version(),
                ))
            })
    }

    /// Reads every stack again; redraws only if the page changed.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        let stacks = self.hub.stacks();
        let home = self.hub.home().to_path_buf();
        let (shapes, doctor, unset, left, live) = self.facts.update(cx, |f, cx| {
            let shapes: Vec<_> = stacks
                .iter()
                .map(|s| if s.running { None } else { f.shape(&s.dir, cx) })
                .collect();
            // The stacks whose own domains are not set up here (Go: their https pills are not offered as links).
            let unset: Vec<String> = stacks
                .iter()
                .filter(|s| f.setup(s, &home, cx).is_some())
                .map(|s| s.key.dir().display().to_string())
                .collect();
            let left = f.leftovers(&home, &stacks, cx).map_or(0, |l| l.len());
            (shapes, f.doctor(&stacks, cx), unset, left, f.live())
        });
        let shape_of = |st: &StackView| {
            stacks
                .iter()
                .position(|s| s.key == st.key)
                .and_then(|i| shapes.get(i).cloned().flatten())
        };
        let mut lib = library(&stacks, &shape_of, self.hints, self.hub.now());
        doze_desk::library::unready(&mut lib, &unset);
        // An app's or a service's pill is the registry's URL for its name: port-less behind the front door (Go).
        self.facts.update(cx, |f, _| {
            doze_desk::library::fronted(&mut lib, |host| f.url_for(&home, host));
        });
        lib.machine = doctor
            .as_ref()
            .map(|d| machine(d, &stacks))
            .unwrap_or_default();
        let repairable = self.repairable_now(live, doctor);
        if (left, repairable) != (self.left, self.repairable) {
            (self.left, self.repairable) = (left, repairable);
            cx.notify();
        }
        if self.others.0.is_none_or(|at| at.elapsed() > OTHERS_EVERY) {
            self.others = (Some(Instant::now()), others(self.hub.home()));
        }
        lib.others = self.others.1.clone();
        if !self.hints.connected
            && stacks
                .iter()
                .any(|s| s.instances.iter().any(|v| v.conns > 0))
        {
            // The third step is done the first time a connection is seen, and stays done.
            self.hints.connected = true;
            crate::prefs::save_hint("connected");
        }
        self.keys = stacks.into_iter().map(|s| s.key).collect();
        let engine = self.hub.engine();
        doze_desk::containers::fill(&mut lib, &engine, self.hub.now_ms());
        let doors = doze_desk::containers::doors::doors(&lib, &engine);
        let glance = doze_desk::containers::glance::glance(&engine, self.hub.now_ms());
        if (&doors, engine.containers.len(), &glance) != (&self.doors, self.held, &self.glance) {
            (self.doors, self.held, self.glance) = (doors, engine.containers.len(), glance);
            cx.notify();
        }
        // The selection walks the stacks, then Home's containers; one that went away falls back to the first row.
        let rows = doze_desk::containers::glance::keys(
            lib.stacks.iter().map(|s| s.key.as_str()),
            &self.glance,
        );
        if self.selected.as_ref().is_none_or(|k| !rows.contains(k)) {
            self.selected = rows.first().cloned();
        }
        if lib != self.lib {
            self.lib = lib;
            cx.notify();
        }
    }

    pub(crate) fn select(&mut self, key: &str, cx: &mut Context<Self>) {
        self.selected = Some(key.to_owned());
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let rows = doze_desk::containers::glance::keys(
            self.lib.stacks.iter().map(|s| s.key.as_str()),
            &self.glance,
        );
        let to = doze_desk::containers::glance::step(&rows, self.selected.as_deref(), by);
        if to.is_some() && to != self.selected {
            self.selected = to;
            cx.notify();
        }
    }

    /// Enter: the selected stack's page, or the selected container's page in the Containers tab.
    pub(super) fn open_selected(&mut self, cx: &mut Context<Self>) {
        let Some(k) = self.selected.clone() else {
            return;
        };
        match doze_desk::containers::glance::container(&k) {
            Some(name) => cx.emit(LibraryEvent::Container(name.to_owned())),
            None => self.open(&k, cx),
        }
    }

    /// Opens the stack `key`'s page.
    pub(crate) fn open(&mut self, key: &str, cx: &mut Context<Self>) {
        let at = self.lib.stacks.iter().position(|s| s.key == key);
        if let Some(k) = at.and_then(|i| self.keys.get(i)) {
            cx.emit(LibraryEvent::Open(k.clone()));
        }
    }

    /// Opens the Containers tab.
    pub(crate) fn open_containers(&mut self, cx: &mut Context<Self>) {
        cx.emit(LibraryEvent::Door(
            doze_desk::containers::doors::Door::Containers,
        ));
    }

    pub(crate) fn say(&mut self, words: &str, cx: &mut Context<Self>) {
        cx.emit(LibraryEvent::Say(words.to_owned()));
    }

    /// The help strip put away for good.
    pub(crate) fn dismiss_steps(&mut self, cx: &mut Context<Self>) {
        self.hints.dismissed = true;
        crate::prefs::save_hint("dismissed");
        self.refresh(cx);
    }

    pub(crate) fn set_density(&mut self, d: Density, cx: &mut Context<Self>) {
        self.density = d;
        crate::prefs::save_density(d.word());
        cx.notify();
    }

    /// Opens a stack's doze.hcl in the person's editor, or its folder in Finder.
    pub(crate) fn reveal(&mut self, dir: &str, file: bool, cx: &mut Context<Self>) {
        self.menu = None;
        let dir = Path::new(dir);
        if file {
            crate::outward::open_path(cx, &dir.join("doze.hcl"));
        } else {
            crate::outward::reveal(cx, dir);
        }
        cx.notify();
    }
}
