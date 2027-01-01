//! Home, direction A ("Pulse"): a live sentence, four tiles, Needs you, the stacks as cards and
//! the last events; on the first run, the promise, three ways in and this Mac's checklist. Every word is doze-desk's
//! ([`doze_desk::pulse`]); this keeps what is selected and which stacks Home watches.
//!
//! While Home shows in a visible window it glances at every running stack ([`doze_desk::Hub::glance`]): their stats
//! come every few seconds, so its memory and connections are live, and stop the moment Home is left or hidden.

// A stack action on Home's card, for the shots (`shot_act`): Home itself has no action buttons.
#[cfg(feature = "capture")]
mod act;
mod cards;
pub(crate) mod empty;
mod head;
pub(crate) mod menu;
mod needs;
mod page;
pub(crate) mod recent;
mod tiles;

pub(crate) use page::ink;

use std::time::{Duration, Instant};

use doze_desk::attention::Attention;
use doze_desk::containers::status::{Own, StatusLine};
use doze_desk::library::{Hints, Library, Other, library, machine, others};
use doze_desk::pulse::{self, Pulse};
use doze_desk::{Hub, StackKey, StackView, Watch};
use gpui::{App, Context, Entity, EventEmitter, FocusHandle, Focusable};

use crate::aside::Aside as _;
use crate::facts::Facts;
use crate::theme::Density;

/// How often the names other programs hold are read again.
const OTHERS_EVERY: Duration = Duration::from_secs(5);

/// What Home asks of the window.
#[derive(Debug, Clone)]
pub(crate) enum LibraryEvent {
    /// Show this stack's page.
    Open(StackKey),
    /// Show the Home or the Containers tab.
    Door(doze_desk::containers::doors::Door),
    /// Say this at the foot for a moment.
    Say(String),
    /// A button on the first run's checklist.
    FirstRun(empty::Act),
    /// A Needs you item's fix pressed on Home.
    Fix(
        Box<doze_desk::attention::Item>,
        Box<doze_desk::attention::Fix>,
    ),
}

/// What the window hands Home: Needs you, the app's own figures and the status line's words, the first-run steps.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Fed {
    pub(crate) attention: Attention,
    pub(crate) own: Own,
    pub(crate) line: StatusLine,
}

/// Home.
pub(crate) struct LibraryView {
    hub: Hub,
    facts: Entity<Facts>,
    pub(crate) lib: Library,
    pub(crate) pulse: Pulse,
    pub(crate) fed: Fed,
    /// The selected card, by key.
    pub(crate) selected: Option<String>,
    pub(crate) density: Density,
    hints: Hints,
    others: (Option<Instant>, Vec<Other>),
    /// The first-run steps the window performs (`shell::first_run`).
    pub(crate) first: Vec<doze_desk::containers::first_run::Step>,
    /// The tab Home shows.
    pub(crate) door: doze_desk::containers::doors::Door,
    /// The Containers screen, drawn behind the Containers tab (the window makes it and hands it over).
    pub(crate) containers: Option<Entity<crate::containers::ContainersView>>,
    /// Home shows (the window's screen is Home's tab): it glances at the running stacks.
    shown: bool,
    glances: Vec<(StackKey, Watch)>,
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
        let (dismissed, connected) = crate::prefs::hints();
        let mut v = LibraryView {
            hub,
            facts,
            lib: Library::default(),
            pulse: Pulse::default(),
            fed: Fed::default(),
            selected: None,
            density: Density::parse(&crate::prefs::density()).unwrap_or_default(),
            hints: Hints {
                dismissed,
                connected,
            },
            others: (None, Vec::new()),
            first: Vec::new(),
            door: doze_desk::containers::doors::Door::default(),
            containers: None,
            shown: false,
            glances: Vec::new(),
            focus: cx.focus_handle(),
        };
        v.refresh(cx);
        v
    }

    /// The window's Needs you, its own figures and the status line's words, when they changed.
    pub(crate) fn feed(&mut self, fed: Fed, cx: &mut Context<Self>) {
        if fed != self.fed {
            self.fed = fed;
            self.refresh(cx);
        }
    }

    /// How many stacks Home glances at now (`shell::home_tests`).
    #[cfg(all(test, feature = "capture"))]
    pub(crate) fn glancing(&self) -> usize {
        self.glances.len()
    }

    /// Home shows, or stops showing: the glances follow.
    pub(crate) fn set_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if shown != self.shown {
            self.shown = shown;
            self.refresh(cx);
        }
    }

    /// Glances at every running stack while Home shows, and at doze's own daemon for the shared containers, whose
    /// memory Home counts once; lets go of the rest.
    fn glance(&mut self, stacks: &[StackView], sharing: Option<&StackView>) {
        let want: Vec<&StackKey> =
            if self.shown && self.door == doze_desk::containers::doors::Door::Stacks {
                stacks
                    .iter()
                    .chain(sharing)
                    .filter(|s| s.running)
                    .map(|s| &s.key)
                    .collect()
            } else {
                Vec::new()
            };
        self.glances.retain(|(k, _)| want.contains(&k));
        for k in want {
            if !self.glances.iter().any(|(g, _)| g == k) {
                self.glances.push((k.clone(), self.hub.glance(k)));
            }
        }
    }

    /// Reads every stack again; redraws only if the page changed.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        let stacks = self.hub.stacks();
        let sharing = self.hub.sharing();
        self.glance(&stacks, sharing.as_ref());
        let (shapes, doctor, unset) = self.facts.update(cx, |f, cx| {
            let shapes: Vec<_> = stacks
                .iter()
                .map(|s| if s.running { None } else { f.shape(s, cx) })
                .collect();
            let unset: Vec<String> = stacks
                .iter()
                .filter(|s| f.setup(s, cx).is_some())
                .map(|s| s.key.dir().display().to_string())
                .collect();
            (shapes, f.doctor(&stacks, cx), unset)
        });
        let shape_of = |st: &StackView| {
            stacks
                .iter()
                .position(|s| s.key == st.key)
                .and_then(|i| shapes.get(i).cloned().flatten())
        };
        let mut lib = library(&stacks, &shape_of, self.hints, self.hub.now());
        doze_desk::library::unready(&mut lib, &unset);
        lib.machine = doctor
            .as_ref()
            .map(|d| machine(d, &stacks))
            .unwrap_or_default();
        self.look_others(cx);
        lib.others = self.others.1.clone();
        let engine = self.hub.engine();
        doze_desk::containers::fill(&mut lib, &engine, self.hub.now_ms());
        let p = pulse::pulse(&pulse::Facts {
            stacks: &stacks,
            sharing: sharing.as_ref(),
            lib: &lib,
            engine: &engine,
            attention: &self.fed.attention,
            own: self.fed.own,
            line: &self.fed.line,
            first: &self.first,
            now: self.hub.now(),
            now_ms: self.hub.now_ms(),
            zone: crate::instance::zone(),
        });
        if self
            .selected
            .as_ref()
            .is_none_or(|k| !p.cards.iter().any(|c| c.key == *k))
        {
            self.selected = p.cards.first().map(|c| c.key.clone());
        }
        if (&lib, &p) != (&self.lib, &self.pulse) {
            (self.lib, self.pulse) = (lib, p);
            if self.draws_home() {
                cx.notify();
            }
        }
    }

    /// Whether this view draws Home. Behind the Containers tab it draws that screen alone, which says itself when it
    /// changed: what moves on Home then (a stack's memory, the app's own figures) is no reason to draw.
    fn draws_home(&self) -> bool {
        self.door == doze_desk::containers::doors::Door::Stacks || self.containers.is_none()
    }

    /// What other doze programs run here, read again now and then, on another thread; the last answer stands meanwhile.
    fn look_others(&mut self, cx: &mut Context<Self>) {
        if self.others.0.is_some_and(|at| at.elapsed() <= OTHERS_EVERY) {
            return;
        }
        self.others.0 = Some(Instant::now());
        let home = self.hub.home().to_path_buf();
        let job = cx.background_executor().aside(move || others(&home));
        cx.spawn(async move |this, cx| {
            let now = job.await;
            let _ = this.update(cx, |v, cx| {
                if v.others.1 != now {
                    v.others.1 = now;
                    v.refresh(cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn select(&mut self, key: &str, cx: &mut Context<Self>) {
        self.selected = Some(key.to_owned());
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let keys: Vec<String> = self.pulse.cards.iter().map(|c| c.key.clone()).collect();
        let to = doze_desk::containers::glance::step(&keys, self.selected.as_deref(), by);
        if to.is_some() && to != self.selected {
            self.selected = to;
            cx.notify();
        }
    }

    /// Enter: the selected stack's page.
    pub(super) fn open_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(k) = self.selected.clone() {
            self.open(&k, cx);
        }
    }

    /// Opens the stack `key`'s page.
    pub(crate) fn open(&mut self, key: &str, cx: &mut Context<Self>) {
        cx.emit(LibraryEvent::Open(StackKey::new(key)));
    }

    pub(crate) fn say(&mut self, words: &str, cx: &mut Context<Self>) {
        cx.emit(LibraryEvent::Say(words.to_owned()));
    }

    pub(crate) fn set_density(&mut self, d: Density, cx: &mut Context<Self>) {
        self.density = d;
        crate::prefs::save_density(d.word());
        cx.notify();
    }
}
