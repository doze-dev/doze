//! Containers in the window: what a person asks of the engine (from Needs you, ⌘K, the menu bar, a page's
//! button), and the way to the Containers tab.

use doze_desk::containers::Ask;
use doze_desk::containers::doors::Door;
use gpui::{Context, Window};

use super::{Root, Screen};
use crate::aside::Aside as _;

impl Root {
    /// One of Home's doors.
    pub(crate) fn go_door(&mut self, door: Door, window: &mut Window, cx: &mut Context<Self>) {
        let screen = match door {
            Door::Stacks => Screen::Library,
            Door::Containers => Screen::Containers,
        };
        self.go(screen, window, cx);
    }

    /// Home (⌘0, its tab, a link): at the door it was last left on, across launches; with none remembered, Stacks,
    /// unless there is no stack and there are containers.
    pub(crate) fn go_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let door = self.home_door(cx);
        self.go_door(door, window, cx);
    }

    /// The door Home opens on.
    pub(crate) fn home_door(&self, cx: &gpui::App) -> Door {
        crate::prefs::page::door()
            .and_then(|w| Door::parse(&w))
            .unwrap_or_else(|| {
                doze_desk::containers::doors::first(&self.library.read(cx).lib, &self.hub.engine())
            })
    }

    /// A batch while the Containers tab is open: the screen, and the doors over it (they say what the stacks hold
    /// too).
    pub(super) fn apply_containers_door(
        &mut self,
        batch: &doze_desk::Batch,
        cx: &mut Context<Self>,
    ) {
        // A stack's instances say which of its containers it turned off (`Hub::stack_off`).
        let stacks_said = batch
            .stacks
            .values()
            .any(|p| p.intersects(doze_desk::Parts::INSTANCES | doze_desk::Parts::LIST));
        // What the shared containers' own daemon says: their memory, who uses each, their journal.
        let sharing = self.hub.sharing().is_some_and(|s| {
            let said = batch.parts(&s.key);
            !said
                .without(doze_desk::Parts::LOGS.union(doze_desk::Parts::CONSOLE))
                .is_empty()
        });
        if !batch.hub.is_empty() || stacks_said || sharing {
            self.containers.update(cx, |c, cx| c.refresh(cx));
        }
        if !batch.hub.is_empty() || !batch.stacks.is_empty() {
            self.library.update(cx, |l, cx| l.refresh(cx));
        }
    }

    /// The Containers tab read again, with the doors over it.
    pub(super) fn refresh_containers_door(&mut self, cx: &mut Context<Self>) {
        self.containers.update(cx, |c, cx| c.refresh(cx));
        self.library.update(cx, |l, cx| l.refresh(cx));
    }

    /// Asks the engine for what `verb` names (a `containers::Ask`'s word) on `target`, off the UI thread, and
    /// says how it went. What changed arrives by itself, as the engine's events.
    pub(crate) fn engine_ask(&mut self, verb: &str, target: &str, cx: &mut Context<Self>) {
        let Some(ask) = Ask::of(verb) else {
            self.say(format!("containers: nothing is called {verb}"), cx);
            return;
        };
        // A clean-up says how it went and its card follows, wherever it was asked from.
        if ask == Ask::Clean {
            self.containers.update(cx, |c, cx| c.clean(cx));
            return;
        }
        // The tab asks it, so that a Start or a Stop from ⌘K or Needs you says so on its row and page as a switch's
        // does; a doze stack's Sleep and Wake go to its stack's daemon from there (`routed`).
        let target = target.to_owned();
        self.containers
            .update(cx, |c, cx| c.ask(ask, &target, false, cx));
    }
}

impl Root {
    /// The Containers tab's view, its words said at the foot.
    pub(super) fn containers_view(
        hub: &doze_desk::Hub,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Entity<crate::containers::ContainersView> {
        use gpui::AppContext as _;
        let view = cx.new(|cx| crate::containers::ContainersView::new(hub.clone(), cx));
        cx.subscribe_in(
            &view,
            window,
            |this, _, ev: &crate::containers::ContainersEvent, window, cx| match ev {
                crate::containers::ContainersEvent::Say(s) => this.say(s.clone(), cx),
                crate::containers::ContainersEvent::Fail(s) => {
                    let s = s.clone();
                    this.acts.update(cx, |a, cx| a.say(s, true, cx));
                }
                crate::containers::ContainersEvent::Ask(d) => {
                    this.containers_dialog((**d).clone(), window, cx)
                }
                crate::containers::ContainersEvent::Stack(key) => {
                    this.go(Screen::Stack(key.clone()), window, cx);
                }
                crate::containers::ContainersEvent::Setting(label) => {
                    this.engine_setting(label, window, cx)
                }
            },
        )
        .detach();
        view
    }
}

impl Root {
    /// The Containers tab at a place a palette row or a Needs you item names: a container's page (`container`,
    /// `logs`, `shell`, `remove` with its Remove… dialog over it, or no section), or one of the tab's pages (`engine`,
    /// `images`, `volumes`).
    pub(crate) fn show_containers(
        &mut self,
        section: &str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::containers::PageTab;
        use doze_desk::containers::Pane;
        self.go(Screen::Containers, window, cx);
        let (name, section) = (name.to_owned(), section.to_owned());
        self.containers.update(cx, |c, cx| match section.as_str() {
            "engine" => c.show(Pane::Engine, cx),
            "images" => c.show(Pane::Images, cx),
            "volumes" => c.show(Pane::Volumes, cx),
            _ if name.is_empty() => c.show(Pane::Containers, cx),
            "logs" => c.open(&name, PageTab::Logs, cx),
            "shell" => c.open(&name, PageTab::Shell, cx),
            // ⌘K's "Remove post-mail…": its page, with the Remove… dialog over it.
            "remove" => {
                c.open(&name, PageTab::Overview, cx);
                c.ask_remove(&name, cx);
            }
            _ => c.open(&name, PageTab::Overview, cx),
        });
    }
}

impl Root {
    /// One of the Containers tab's questions over the window; its answer goes back to the tab.
    pub(crate) fn containers_dialog(
        &mut self,
        dialog: doze_desk::act::Dialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::overlays::Overlay;
        use crate::overlays::dialog::{DialogEvent, DialogView};
        use doze_desk::containers::sheets;
        use gpui::AppContext as _;
        let agreed = dialog.agreed.clone().unwrap_or_default();
        // The reading its question was put from: the yes goes to that engine, or nowhere.
        let readings = self.containers.read(cx).state.readings;
        let ask = crate::act::Ask { key: None, dialog };
        let v = cx.new(|cx| DialogView::new(ask, window, cx));
        cx.subscribe_in(&v, window, move |this, _, ev: &DialogEvent, window, cx| {
            this.close(window, cx);
            let DialogEvent::Chose(b, _) = ev else { return };
            let (verb, targets) = (b.verb.clone(), b.targets.clone());
            if sheets::asks_the_engine(&verb)
                && let Err(why) = this.hub.engine().still(readings)
            {
                this.containers.update(cx, |c, cx| c.fail(why, cx));
                return;
            }
            match verb.as_str() {
                // `doze containers default`, behind the system's password prompt, refused as the command refuses.
                sheets::VERB_DEFAULT => this.containers.update(cx, |c, cx| {
                    c.run_tool(doze_desk::containers::tools::Tool::MakeDefault, cx);
                }),
                sheets::VERB_SHOW => this.show_containers("", "", window, cx),
                sheets::VERB_SLEEP => this.containers.update(cx, |c, cx| {
                    c.ask(doze_desk::containers::Ask::SleepEngine, "", true, cx);
                }),
                sheets::VERB_CLEAR => this.containers.update(cx, |c, cx| {
                    c.ask_each(doze_desk::containers::Ask::Remove, &targets, cx);
                }),
                // A stack's container's Remove…: Remove goes behind the Undo bar, as one's own does; Turn off asks
                // its stack's daemon (`routed`), as its page's Turn off does.
                sheets::VERB_REMOVE => this
                    .containers
                    .update(cx, |c, cx| c.remove_later(targets, cx)),
                sheets::VERB_TURN_OFF => this.containers.update(cx, |c, cx| {
                    for t in &targets {
                        c.ask(doze_desk::containers::Ask::Stop, t, false, cx);
                    }
                }),
                sheets::VERB_REMOVE_VOLUME => this.containers.update(cx, |c, cx| {
                    c.ask_each(doze_desk::containers::Ask::RemoveVolume, &targets, cx);
                }),
                // A shared container's questions: each names the image, or the stack whose data goes.
                word => this.containers.update(cx, |c, cx| {
                    c.shared_chosen(word, &targets, agreed.clone(), cx)
                }),
            }
        })
        .detach();
        self.show_overlay(Overlay::Dialog(v), cx);
    }
}

/// The preferences' note that the app has looked for an engine `dzc` installed (`hints.containers_adopted`).
const ADOPT_LOOKED: &str = "containers_adopted";

impl Root {
    /// Once: the first time an engine answers, the app reads who installed it (the engine's own
    /// record) and where docker points, off the UI thread; if `dzc` installed it and it holds something, the notice
    /// "Your containers are already here" shows. Whatever it finds, it never looks again (the preferences note it),
    /// and within a run it looks at most once. A shot or a test has no preferences: nothing shows there.
    #[cfg(unix)]
    pub(super) fn adoption_tick(&mut self, cx: &mut Context<Self>) {
        use doze_desk::containers::{Reach, adopt};
        if self.status.adopt_looked {
            return;
        }
        let answers = {
            let e = self.hub.engine();
            e.reach == Reach::Connected && e.engine.is_some()
        };
        if !answers {
            return;
        }
        self.status.adopt_looked = true;
        if !crate::prefs::once_due(ADOPT_LOOKED) {
            return;
        }
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let (doors, docker) = cx
                .background_executor()
                .aside(move || (hub.engine_doors(), hub.docker_pointing()))
                .await;
            let _ = this.update(cx, |r, cx| {
                crate::prefs::save_hint(ADOPT_LOOKED);
                let e = r.hub.engine();
                if adopt::due(&e, &doors) {
                    let d = Box::new(adopt::notice(&e, docker.as_ref()));
                    r.containers.update(cx, |_, cx| {
                        cx.emit(crate::containers::ContainersEvent::Ask(d));
                    });
                }
            });
        })
        .detach();
    }

    #[cfg(not(unix))]
    pub(super) fn adoption_tick(&mut self, _: &mut Context<Self>) {}
}

impl Root {
    /// Home's door keys (⌘⇧S, ⌘⇧C), from anywhere in the window.
    pub(super) fn on_doors(d: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        use crate::actions::{ContainersDoor, StacksDoor};
        use gpui::InteractiveElement as _;
        d.on_action(cx.listener(|this, _: &StacksDoor, window, cx| {
            this.go_door(Door::Stacks, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ContainersDoor, window, cx| {
            this.go_door(Door::Containers, window, cx);
        }))
    }
}

impl Root {
    /// Home shows `door`: the Library draws it, the door is remembered, and the door's own list takes the keys.
    pub(super) fn enter_door(&mut self, door: Door, window: &mut Window, cx: &mut Context<Self>) {
        use gpui::Focusable as _;
        self.inside = None;
        self.overview.update(cx, |o, _| o.hide());
        self.library.update(cx, |l, cx| {
            l.door = door;
            l.refresh(cx);
            cx.notify();
        });
        crate::prefs::page::save_door(door.word());
        let f = match door {
            Door::Stacks => self.library.focus_handle(cx),
            Door::Containers => {
                self.containers.update(cx, |c, cx| c.entered(cx));
                self.containers.focus_handle(cx)
            }
        };
        window.focus(&f, cx);
    }

    /// The window's first page: Home at its remembered door, or the page `screen` names.
    pub(super) fn open_first(
        &mut self,
        screen: Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The Containers screen is Home's Containers tab: the Library draws it there.
        let c = self.containers.clone();
        self.library.update(cx, |l, _| l.containers = Some(c));
        if screen == Screen::Library {
            self.go_home(window, cx);
        } else {
            self.go(screen, window, cx);
        }
    }
}

impl Root {
    /// The sheet that changes the engine's setting `label` (the Engine page's Change…), over the window: its fields
    /// hold what is kept, a field that cannot be read or that the engine refuses is said under it while the sheet
    /// stays, and what changed is said at the foot. Nothing when the settings are not known.
    pub(crate) fn engine_setting(
        &mut self,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::overlays::Overlay;
        use crate::overlays::form::{FormEvent, FormView, Sheet};
        use doze_desk::containers::settings;
        use doze_desk::page::form::Form;
        use gpui::AppContext as _;
        let engine = self.hub.engine();
        let Some((about, action)) = settings::sheet(&engine.settings, label) else {
            return;
        };
        let readings = engine.readings;
        let hub = self.hub.clone();
        let sheet = Sheet {
            form: Form::new(&about, &action),
            send: std::sync::Arc::new(move |values| {
                Ok(settings::send(&hub, readings, label, &values))
            }),
            go: Some("Save"),
            shows: Some(|form, id| {
                let held = form.fields().iter().zip(&form.values);
                let values = held.map(|(f, v)| (f.id.clone(), v.clone())).collect();
                settings::shows(&form.action.id, id, &values)
            }),
        };
        let v = cx.new(|cx| FormView::sheet(sheet, window, cx));
        cx.subscribe_in(&v, window, |this, _, ev: &FormEvent, window, cx| {
            this.close(window, cx);
            if let FormEvent::Done(said) = ev {
                this.say(said.clone(), cx);
                this.containers.update(cx, |c, cx| c.refresh(cx));
            }
        })
        .detach();
        self.show_overlay(Overlay::Form(v), cx);
    }
}
