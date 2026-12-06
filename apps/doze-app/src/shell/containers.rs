//! Containers in the window: what a person asks of the engine (from Needs you, ⌘K, the menu bar, a page's
//! button), and the way to the Containers tab.

use doze_desk::containers::Ask;
use gpui::{Context, Window};

use super::Root;

impl Root {
    /// The Containers tab. Opening it is a hint to the engine that it may be needed soon.
    pub(crate) fn open_containers(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.hub.engine_hint();
        self.say("the Containers tab is not built yet", cx);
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
