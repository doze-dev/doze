//! Containers in the window: what a person asks of the engine (from Needs you, ⌘K, the menu bar, a page's
//! button), and the way to the Containers tab.

use doze_desk::containers::Ask;
use gpui::{Context, Window};

use super::{Root, Screen};

impl Root {
    /// The Containers tab. Opening it is a hint to the engine that it may be needed soon.
    pub(crate) fn open_containers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Screen::Containers, window, cx);
    }

    /// Asks the engine for what `verb` names (a `containers::Ask`'s word) on `target`, off the UI thread, and
    /// says how it went. What changed arrives by itself, as the engine's events.
    pub(crate) fn engine_ask(&mut self, verb: &str, target: &str, cx: &mut Context<Self>) {
        let Some(ask) = Ask::of(verb) else {
            self.say(format!("containers: nothing is called {verb}"), cx);
            return;
        };
        let (hub, target) = (self.hub.clone(), target.to_owned());
        let asked = cx
            .background_executor()
            .spawn(async move { hub.engine_ask(ask, &target, false) });
        let acts = self.acts.clone();
        cx.spawn(async move |_, cx| {
            if let Err(why) = asked.await {
                acts.update(cx, |a, cx| a.say(why, true, cx));
            }
        })
        .detach();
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
                crate::containers::ContainersEvent::Ask(d) => {
                    this.containers_dialog((**d).clone(), window, cx)
                }
            },
        )
        .detach();
        view
    }
}

impl Root {
    /// The Containers tab at a place a palette row or a Needs you item names: a container's page (`container`,
    /// `logs`, `shell`, or no section), or one of the tab's pages (`engine`, `images`, `volumes`).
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
            _ => c.open(&name, PageTab::Overview, cx),
        });
    }
}

/// What the default-Docker sheet's "Use Doze" says until track P1 builds it: the app does nothing to the machine.
pub(crate) const DEFAULT_NOT_BUILT: &str =
    "Making Doze the default Docker is not built yet: nothing was changed";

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
        let ask = crate::act::Ask { key: None, dialog };
        let v = cx.new(|cx| DialogView::new(ask, window, cx));
        cx.subscribe_in(&v, window, |this, _, ev: &DialogEvent, window, cx| {
            this.close(window, cx);
            let DialogEvent::Chose(b, _) = ev else { return };
            let (verb, targets) = (b.verb.clone(), b.targets.clone());
            match verb.as_str() {
                sheets::VERB_DEFAULT => this.say(DEFAULT_NOT_BUILT, cx),
                sheets::VERB_SLEEP => this.containers.update(cx, |c, cx| {
                    c.ask(doze_desk::containers::Ask::SleepEngine, "", true, cx);
                }),
                sheets::VERB_CLEAR | sheets::VERB_REMOVE => this.containers.update(cx, |c, cx| {
                    c.ask_each(doze_desk::containers::Ask::Remove, &targets, cx);
                }),
                sheets::VERB_REMOVE_VOLUME => this.containers.update(cx, |c, cx| {
                    c.ask_each(doze_desk::containers::Ask::RemoveVolume, &targets, cx);
                }),
                _ => {}
            }
        })
        .detach();
        self.show_overlay(Overlay::Dialog(v), cx);
    }
}
