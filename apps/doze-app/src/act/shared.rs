//! Acting where other stacks may feel it: a verb on a container a stack shares, and a start that would change one for
//! them or that leaves data behind. What touches every stack is done in Containers (`crate::containers`), never from a
//! stack's own page.

use doze_control::Verb;
use doze_desk::act::{Failure, StackAction};
use doze_desk::{StackKey, shared};
use gpui::Context;

use super::Acts;
use crate::aside::Aside as _;

impl Acts {
    /// A verb on `name`, a container a stack shares: says where it is done.
    pub(super) fn shared_verb(&mut self, name: &str, verb: Verb, cx: &mut Context<Self>) {
        self.say(shared::refused(name, verb), true, cx);
    }

    /// Restarts the stack; first a question when its doze.hcl on disk asks for a shared container that others use with
    /// other settings, or turned `shared` on or off, since what is in a container does not move, or when it would cut a first start.
    pub(super) fn restart_stack(&mut self, key: &StackKey, cx: &mut Context<Self>) {
        let (hub, key) = (self.hub.clone(), key.clone());
        cx.spawn(async move |this, cx| {
            let ahead = {
                let (hub, key) = (hub.clone(), key.clone());
                cx.background_executor()
                    .aside(move || hub.ahead(&key))
                    .await
            };
            let _ = this.update(cx, |a, cx| {
                let ask = hub.stack(&key).and_then(|st| {
                    let d = if ahead.differs.is_empty() {
                        let turned = shared::turned_dialog(&st, &ahead.turned);
                        match turned.needed {
                            true => turned,
                            false => doze_desk::act::restart_stack_dialog(&st),
                        }
                    } else {
                        let (differs, turned) = (&ahead.differs, &ahead.turned);
                        shared::differs_dialog(&st, differs, turned, &StackAction::Restart)
                    };
                    d.needed.then(|| doze_desk::act::first_start::tell(&st, d))
                });
                match ask {
                    Some(d) => a.ask(Some(&key), d, cx),
                    None => a.run_stack(&key, StackAction::Restart, cx),
                }
            });
        })
        .detach();
    }

    /// The question `f` was refused for, when it was for a shared container's settings or for data that is there: a stopped
    /// stack has no daemon to say so before, so its up does.
    pub(crate) fn ask_change(&mut self, key: &StackKey, f: &Failure, cx: &mut Context<Self>) {
        let Some(st) = self.hub.stack(key) else {
            return;
        };
        if let Some((old, action)) = f.old_folder.as_deref() {
            let d = doze_desk::act::old_folder_dialog(&st.name, old, action);
            self.ask(Some(key), d, cx);
        }
        if let Some((leaves, action)) = f.leaves.as_deref() {
            let d = doze_desk::act::leaves_dialog(&st.name, leaves, action);
            self.ask(Some(key), d, cx);
        }
        if let Some((differs, action)) = f.differs.as_deref() {
            let d = shared::differs_dialog(&st, differs, &[], action);
            self.ask(Some(key), d, cx);
        }
    }
}
