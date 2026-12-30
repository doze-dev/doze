//! Removing a container goes behind an Undo bar: `container.remove` is sent only when the bar has gone, so a slip
//! of the hand costs nothing; a Compose project's Remove project sends its members' together. A volume keeps its typed
//! word (Volumes, later); this is for containers alone.

use std::time::Duration;

use doze_desk::containers::Ask;
use gpui::{Context, div, prelude::*, px};

use super::ContainersView;
use crate::instance::ui::{button, card};
use crate::kit::s;
use crate::theme::{Tokens, ty};

/// Containers that go once the Undo bar has gone.
#[derive(Debug, Clone)]
pub(crate) struct Leaving {
    /// Which showing of the bar this is.
    round: u64,
    /// What the list calls them.
    pub(crate) names: Vec<String>,
    /// Which they are: what the engine is asked for, name by name.
    ids: Vec<String>,
    /// The Compose project they are, when Remove project asked.
    pub(crate) project: Option<String>,
}

impl Leaving {
    /// Keeps those that `held` says the engine has, by id; `false` when none is left.
    pub(super) fn keep(&mut self, held: impl Fn(&str) -> bool) -> bool {
        let stay: Vec<(String, String)> = std::mem::take(&mut self.names)
            .into_iter()
            .zip(std::mem::take(&mut self.ids))
            .filter(|(_, id)| held(id))
            .collect();
        (self.names, self.ids) = stay.into_iter().unzip();
        !self.names.is_empty()
    }
}

/// How long the Undo bar stays before the remove is sent.
pub(crate) const UNDO_FOR: Duration = Duration::from_secs(6);

impl ContainersView {
    /// Removes `names` once [`UNDO_FOR`] has passed, unless Undo is pressed first. A container page being left for
    /// the list, as it is about to go.
    pub(crate) fn remove_later(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        self.remove_later_of(names, None, cx);
    }

    /// [`Self::remove_later`], for the members of the Compose project `project` when Remove project asked.
    pub(crate) fn remove_later_of(
        &mut self,
        names: Vec<String>,
        project: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.flush(cx);
        let round = self.pending.as_ref().map_or(1, |l| l.round + 1);
        let ids = names.iter().map(|n| self.id_of(Ask::Remove, n)).collect();
        self.pending = Some(Leaving {
            round,
            names,
            ids,
            project,
        });
        self.open = None;
        self.refresh(cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(UNDO_FOR).await;
            let _ = this.update(cx, |v, cx| {
                if v.pending.as_ref().is_some_and(|l| l.round == round) {
                    v.flush(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Remove… on `name` (its page's button, ⌘K's row): a doze stack's container asks first, since its stack makes it
    /// again at the next `doze up` and Turn off is the way to keep it gone (`remove::stack_remove`); one of the
    /// person's own goes behind the Undo bar at once, as it always has.
    pub(crate) fn ask_remove(&mut self, name: &str, cx: &mut Context<Self>) {
        match doze_desk::containers::remove::stack_remove(&self.hub.engine(), name) {
            Some(d) => {
                let d = self.hub.tells_first_start(name, d);
                cx.emit(super::ContainersEvent::Ask(Box::new(d)));
            }
            None => self.remove_later(vec![name.to_owned()], cx),
        }
    }

    /// Sends the removes now (the bar's time is up, or another remove takes its place).
    fn flush(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.pending.take() {
            for (name, id) in l.names.iter().zip(l.ids) {
                self.ask_by(Ask::Remove, name, id, true, cx);
            }
        }
    }

    /// Undo: nothing is removed.
    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        if self.pending.take().is_some() {
            cx.notify();
        }
    }

    /// Asks `ask` of each of `names`, with the person's yes.
    pub(crate) fn ask_each(&mut self, ask: Ask, names: &[String], cx: &mut Context<Self>) {
        for n in names {
            self.ask(ask, n, true, cx);
        }
    }

    /// The names a remove is waiting on, for the list to leave out while the bar shows.
    pub(crate) fn removing(&self) -> &[String] {
        self.pending.as_ref().map_or(&[], |l| l.names.as_slice())
    }
}

/// The Undo bar, while a remove waits.
pub(super) fn bar(
    t: &Tokens,
    v: &ContainersView,
    cx: &mut Context<ContainersView>,
) -> Option<gpui::Div> {
    let names = v.removing();
    if names.is_empty() {
        return None;
    }
    let project = v.pending.as_ref().and_then(|l| l.project.as_deref());
    let said = doze_desk::containers::remove::removing(names, project);
    Some(
        card(t)
            .flex_row()
            .items_center()
            .gap(px(12.))
            .child(div().flex_1().text_size(px(ty::SM_UP)).child(s(&said)))
            .child(
                button(t, "ct-undo", "Undo", "", true)
                    .on_click(cx.listener(|v, _, _, cx| v.undo(cx))),
            ),
    )
}
