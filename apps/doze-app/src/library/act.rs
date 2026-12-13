//! A stack action asked of Home (the shots stage one this way; a person acts from ⌘K or the stack's page). It goes
//! through `crate::act`, which marks the stack busy while it runs.

use doze_desk::StackKey;
use doze_desk::act::StackAction;
use gpui::Context;

use super::LibraryView;

impl LibraryView {
    /// Acts on the stack keyed `key`, selecting its card.
    pub(crate) fn act(&mut self, key: &str, action: StackAction, cx: &mut Context<Self>) {
        self.selected = Some(key.to_owned());
        cx.notify();
        if let Some(acts) = crate::act::acts(cx) {
            acts.update(cx, |a, cx| a.stack(&StackKey::new(key), action, cx));
        }
    }
}
