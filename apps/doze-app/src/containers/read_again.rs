//! The containers engine was read again on a new connection, and what answers there may be another engine (an update,
//! another home) with other containers under the same names. What the tab keeps by a container's name goes with the
//! container it was of: a page, a shell, an open menu, a log, an ask under way. The same engine keeps them all.

use doze_desk::containers::EngineState;
use gpui::Context;

use super::ContainersView;

/// The id of the container that `e` calls `name`.
fn id<'a>(e: &'a EngineState, name: &str) -> Option<&'a str> {
    let c = e.containers.iter().find(|c| c.name == name)?;
    Some(c.id.as_str())
}

impl ContainersView {
    /// Lets go of what was kept of the containers that `now`, read on a new connection, does not hold.
    pub(super) fn read_again(&mut self, now: &EngineState, cx: &mut Context<Self>) {
        if self.state.readings == now.readings {
            return;
        }
        let before = std::mem::take(&mut self.state);
        let gone = |name: &str| id(&before, name).is_some_and(|was| id(now, name) != Some(was));
        for c in before.containers.iter().filter(|c| gone(&c.name)) {
            self.acts.refused(&c.name);
            self.tails.remove(&c.name);
        }
        if let Some(l) = &mut self.pending
            && !l.keep(|id| now.containers.iter().any(|c| c.id == id))
        {
            self.pending = None;
        }
        if self.menu.as_ref().is_some_and(|(name, _)| gone(name)) {
            self.menu = None;
        }
        if self.log.as_ref().is_some_and(|(name, _)| gone(name)) {
            self.log = None;
        }
        if gone(&self.files.at.0) {
            self.files = super::files::FilesPane::default();
        }
        if self.revealed.as_deref().is_some_and(gone) {
            self.revealed = None;
        }
        // Its page goes back to the list, and its shell ends with it: no key typed there reaches another container.
        if let Some(name) = self.open.take_if(|name| gone(name)) {
            self.say(format!("{name} is no longer in the containers engine."), cx);
        }
        self.state = before;
    }
}
