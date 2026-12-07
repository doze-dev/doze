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
        cx: &mut Context<Self>,
    ) -> gpui::Entity<crate::containers::ContainersView> {
        use gpui::AppContext as _;
        let view = cx.new(|cx| crate::containers::ContainersView::new(hub.clone(), cx));
        cx.subscribe(
            &view,
            |this, _, ev: &crate::containers::ContainersEvent, cx| match ev {
                crate::containers::ContainersEvent::Say(s) => this.say(s.clone(), cx),
            },
        )
        .detach();
        view
    }
}
