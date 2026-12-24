//! Acting where other stacks may feel it: a verb on a container a stack shares, and a restart that would start one
//! empty. What touches every stack is done in Containers (`crate::containers`), never from a stack's own page.

use doze_control::Verb;
use doze_desk::act::StackAction;
use doze_desk::{StackKey, StackView, shared};
use gpui::Context;

use super::Acts;

impl Acts {
    /// A verb on `name`, a container the stack `st` shares: its reset asks about this stack's own part; every other
    /// says where it is done.
    pub(super) fn shared_verb(
        &mut self,
        key: &StackKey,
        st: &StackView,
        name: &str,
        verb: Verb,
        cx: &mut Context<Self>,
    ) {
        if let Some(said) = shared::refused(name, verb) {
            self.say(said, true, cx);
            return;
        }
        let all = self.hub.shared();
        let whole = self
            .hub
            .shared_image(key, name)
            .and_then(|image| shared::find(&all, &image));
        self.ask(Some(key), shared::reset_part_dialog(st, name, whole), cx);
    }

    /// Restarts the stack; first a question when `shared` was turned on or off in its doze.hcl, since what is in the
    /// container then does not move and the stack starts on an empty one.
    pub(super) fn restart_stack(&mut self, key: &StackKey, cx: &mut Context<Self>) {
        let (hub, key) = (self.hub.clone(), key.clone());
        cx.spawn(async move |this, cx| {
            let turned = {
                let (hub, key) = (hub.clone(), key.clone());
                cx.background_executor()
                    .spawn(async move { hub.starts_empty(&key) })
                    .await
            };
            let _ = this.update(cx, |a, cx| match hub.stack(&key) {
                Some(st) if !turned.is_empty() => {
                    a.ask(Some(&key), shared::turned_dialog(&st, &turned), cx);
                }
                _ => a.run_stack(&key, StackAction::Restart, cx),
            });
        })
        .detach();
    }
}
