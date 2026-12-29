//! Becoming the default Docker from the app: the question asked once, the first time a container
//! is started from the app and only where `doze containers default` would take the socket; "Use Doze" and the Docker
//! card's undo run that command through the commands' library, behind the system's own password prompt.

use doze_desk::containers::sheets;
use doze_desk::containers::tools::{Said, Tool};
use gpui::Context;

use super::{ContainersEvent, ContainersView};
use crate::aside::Aside as _;

/// The preferences' note that the question was asked (`hints.containers_default`).
const ASKED: &str = "containers_default";

impl ContainersView {
    /// Asks "Use Doze for every Docker tool?" if it was never asked and the default socket would be taken (free, or
    /// a link left by a Docker that is gone): never while another Docker holds it or may put it back. Docker's side
    /// is read off the UI thread. A shot or a test has no preferences, so it is never asked there.
    pub(crate) fn offer_default_once(&mut self, cx: &mut Context<Self>) {
        if !crate::prefs::once_due(ASKED) {
            return;
        }
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let card = cx
                .background_executor()
                .aside(move || hub.docker_card())
                .await;
            let _ = this.update(cx, |v, cx| {
                if card.offer_default && crate::prefs::once_due(ASKED) {
                    crate::prefs::save_hint(ASKED);
                    cx.emit(ContainersEvent::Ask(Box::new(sheets::default_docker(
                        card.pointed,
                    ))));
                }
                v.docker = Some(card);
            });
        })
        .detach();
    }

    /// After "Use Doze" or its undo: what the command said goes at the foot (the Engine page shows it whole), and
    /// the Docker card is read again, so its rows and buttons say what is true now.
    pub(super) fn after_default(&mut self, said: &Said, cx: &mut Context<Self>) {
        if !matches!(said.tool, Tool::MakeDefault | Tool::GiveBackDefault) {
            return;
        }
        if let Some(first) = said.text.lines().map(str::trim).find(|l| !l.is_empty()) {
            self.say(first.to_owned(), cx);
        }
        self.docker = None;
        self.fetch(cx);
    }

    /// Docker's files changed (the hub's watch: `docker context use`, the default socket taken or given back): the
    /// card is read again if the Engine page shows, else when it next does, so it agrees with the status line.
    pub(crate) fn docker_moved(&mut self, cx: &mut Context<Self>) {
        self.docker = None;
        if self.pane == doze_desk::containers::Pane::Engine {
            self.fetch(cx);
        }
    }
}
