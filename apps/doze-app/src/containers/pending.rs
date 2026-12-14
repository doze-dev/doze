//! Asks under way: a Start, Stop or Restart pressed on a container (or a project's button) is kept in
//! [`doze_desk::containers::pending`] from the press until the engine's events show it done, or until its time limit,
//! when the failure path says so at the foot. The words are doze-desk's; this presses, reads and watches the clock.

use std::time::Duration;

use doze_desk::act::Busy;
use doze_desk::containers::EngineState;
use doze_desk::containers::pending::LIMIT_MS;
use gpui::Context;

use super::ContainersView;

impl ContainersView {
    /// Presses `busy` on the container `name`: `false` when it is under way already, so nothing more is asked. A
    /// name the engine does not list is asked all the same, with nothing to show meanwhile.
    pub(super) fn press(&mut self, name: &str, busy: Busy, cx: &mut Context<Self>) -> bool {
        let now = self.hub.now_ms();
        let Some(c) = self.state.containers.iter().find(|c| c.name == name) else {
            return true;
        };
        if !self.acts.press(c, busy, now) {
            return false;
        }
        self.watch_late(cx);
        self.refresh(cx);
        true
    }

    /// The engine refused the ask on `name`: it is no longer under way, and the refusal is said.
    pub(super) fn refused(&mut self, name: &str, why: String, cx: &mut Context<Self>) {
        self.acts.refused(name);
        self.fail(why, cx);
        self.refresh(cx);
    }

    /// Reads the asks against what the engine says now: done ones leave quietly, late ones through the failure path.
    pub(super) fn settle(&mut self, state: &EngineState, cx: &mut Context<Self>) {
        if self.acts.is_empty() {
            return;
        }
        for s in self.acts.settle(&state.containers, self.hub.now_ms()) {
            if let Some(said) = s.said() {
                self.fail(said, cx);
            }
        }
    }

    /// Looks again once an ask's time is up, in case no event comes to look for it.
    pub(super) fn watch_late(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(LIMIT_MS + 100))
                .await;
            let _ = this.update(cx, |v, cx| v.refresh(cx));
        })
        .detach();
    }
}
