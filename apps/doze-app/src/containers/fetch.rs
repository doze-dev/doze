//! What the tab asks off the UI thread: the facts a page shows that the engine's events do not bring (Docker's side,
//! the engine's settings, a container's kept log), an engine operation for a button or a key, and the engine's tools.

use doze_desk::act::Busy;
use doze_desk::containers::last_word::NOT_SENT;
use doze_desk::containers::logs::LogRead;
use doze_desk::containers::tools::Tool;
use doze_desk::containers::{Ask, Pane, sheets};
use gpui::Context;

use super::{ContainersEvent, ContainersView, routed};
use crate::aside::Aside as _;

/// The engine's refusal `why` of the container `id`, by the name the page calls it.
pub(super) fn named(why: &str, id: &str, name: &str) -> String {
    why.replace(id, name)
}

impl ContainersView {
    /// What the page needs that the engine's events do not bring: Docker's side on the Engine page, the open
    /// container's log. Each is read once per visit, off the UI thread.
    pub(super) fn fetch(&mut self, cx: &mut Context<Self>) {
        // The engine's settings, each time its page opens.
        self.read_settings(cx);
        if self.pane == Pane::Engine && self.docker.is_none() {
            let hub = self.hub.clone();
            cx.spawn(async move |this, cx| {
                let card = cx
                    .background_executor()
                    .aside(move || hub.docker_card())
                    .await;
                let _ = this.update(cx, |v, cx| {
                    v.docker = Some(card);
                    cx.notify();
                });
            })
            .detach();
        }
        let Some(name) = self.open.clone() else {
            return;
        };
        if self.tab == super::PageTab::Files {
            self.files_fetch(cx);
        }
        if self.log.as_ref().is_some_and(|(n, _)| *n == name) {
            return;
        }
        if self.reading_log.as_ref().is_none_or(|(n, _)| *n != name) {
            let wait = crate::held::after(cx, |v: &mut ContainersView| {
                if let Some((_, wait)) = &mut v.reading_log {
                    *wait = None;
                }
            });
            self.reading_log = Some((name.clone(), Some(wait)));
        }
        let (hub, called) = (self.hub.clone(), self.log_name(&name));
        let who = self.held_id(&called);
        let id = who.clone();
        cx.spawn(async move |this, cx| {
            let lines = cx
                .background_executor()
                .aside(move || hub.container_log(&who, 200))
                .await;
            let lines = lines.map_err(|why| named(&why, &id, &called));
            let _ = this.update(cx, |v, cx| {
                if v.reading_log.as_ref().is_some_and(|(n, _)| *n == name) {
                    v.reading_log = None;
                }
                v.log = Some((name, LogRead::of(lines)));
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks the engine for `ask` on `target` (`force`: the person said yes to what it stops), off the UI thread; a
    /// doze stack's Sleep and Wake go to its stack's daemon instead ([`routed`]). A Start or a Stop says so on its
    /// row and its page until the engine shows it done; pressed again meanwhile, it asks nothing more. The engine is
    /// asked for the very container on the page ([`Self::id_of`]): one of the same name in another engine is not it.
    pub(crate) fn ask(&mut self, ask: Ask, target: &str, force: bool, cx: &mut Context<Self>) {
        let id = self.id_of(ask, target);
        self.ask_by(ask, target, id, force, cx);
    }

    /// What the engine is asked for: the id of the container `target` that the page shows. A name stands for itself where
    /// the page knows no such container, and for what has no id (a volume).
    pub(super) fn id_of(&self, ask: Ask, target: &str) -> String {
        match ask {
            Ask::Start | Ask::Sleep | Ask::Stop | Ask::Remove => self.held_id(target),
            Ask::WakeEngine | Ask::SleepEngine | Ask::Clean | Ask::RemoveVolume => {
                target.to_owned()
            }
        }
    }

    /// The id of the container that the page shows as `name`, or the name where it knows none.
    pub(super) fn held_id(&self, name: &str) -> String {
        let held = self.state.containers.iter().find(|c| c.name == name);
        held.map_or_else(|| name.to_owned(), |c| c.id.clone())
    }

    /// [`Self::ask`] of the container `id`, which the page calls `target`.
    pub(super) fn ask_by(
        &mut self,
        ask: Ask,
        target: &str,
        id: String,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        if routed::to_stack(&self.hub, ask, target, cx) {
            return;
        }
        if self.state.is_last_word() {
            self.fail(NOT_SENT, cx);
            return;
        }
        if ask == Ask::SleepEngine && !force {
            let first = self.hub.first_starts();
            if let Some(d) = sheets::sleep_engine(&self.state, first) {
                cx.emit(ContainersEvent::Ask(Box::new(d)));
                return;
            }
        }
        let busy = match ask {
            Ask::Start => Some(Busy::Starting),
            Ask::Stop => Some(Busy::Stopping),
            _ => None,
        };
        if busy.is_some_and(|b| !self.press(target, b, cx)) {
            return;
        }
        let (hub, target) = (self.hub.clone(), target.to_owned());
        cx.spawn(async move |this, cx| {
            let who = id.clone();
            let asked = cx
                .background_executor()
                .aside(move || hub.engine_ask(ask, &who, force))
                .await;
            let _ = this.update(cx, |v, cx| match asked {
                Err(why) => v.refused(&target, named(&why, &id, &target), cx),
                // A container started from the app: the moment the board offers the default-Docker question, once.
                Ok(()) if ask == Ask::Start => v.offer_default_once(cx),
                Ok(()) => {}
            });
        })
        .detach();
        cx.notify();
    }

    /// `engine.warm`, off the UI thread; the engine's event moves the pressed choice, a refusal is said.
    pub(crate) fn keep_warm(&mut self, secs: Option<u64>, cx: &mut Context<Self>) {
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let asked = cx
                .background_executor()
                .aside(move || hub.engine_keep_warm(secs))
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Err(why) = asked {
                    v.refused("", why, cx);
                }
            });
        })
        .detach();
    }

    /// The clean-up the Images card and Needs you's "Clean up" ask for, off the UI thread: its button says
    /// "Removing…" until the engine answers, then the foot says what went (or why nothing did) and the page shows
    /// the images read again, the card gone once nothing is left. A second click while it runs asks nothing.
    pub(crate) fn clean(&mut self, cx: &mut Context<Self>) {
        if self.cleaning {
            return;
        }
        self.cleaning = true;
        self.refresh(cx);
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_executor()
                .aside(move || hub.engine_clean())
                .await;
            let _ = this.update(cx, |v, cx| {
                v.cleaning = false;
                let said = doze_desk::containers::clean::said(&answer);
                if answer.is_ok() {
                    v.say(said, cx);
                } else {
                    v.fail(said, cx);
                }
                v.refresh(cx);
            });
        })
        .detach();
    }

    /// Runs "Run the checks" or "Engine log" through the commands' library, off the UI thread.
    pub(crate) fn run_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        self.running = Some(tool);
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let said = cx
                .background_executor()
                .aside(move || hub.engine_tool(tool, crate::VERSION.trim_start_matches('v')))
                .await;
            let _ = this.update(cx, |v, cx| {
                v.running = None;
                v.after_default(&said, cx);
                v.said = Some(said);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Restart on a row's menu: Stop, then Start once the engine has said it stopped, off the UI thread. The engine
    /// has no restart of its own; a doze stack's container is its stack's to restart, so it is not offered there.
    pub(crate) fn restart(&mut self, name: &str, cx: &mut Context<Self>) {
        if !self.press(name, Busy::Restarting, cx) {
            return;
        }
        let (hub, who) = (self.hub.clone(), name.to_owned());
        let id = self.id_of(Ask::Stop, name);
        let target = id.clone();
        cx.spawn(async move |this, cx| {
            let asked = cx
                .background_executor()
                .aside(move || {
                    hub.engine_ask(Ask::Stop, &target, false)?;
                    hub.engine_ask(Ask::Start, &target, false)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Err(why) = asked {
                    v.refused(&who, named(&why, &id, &who), cx);
                }
            });
        })
        .detach();
    }

    /// Whether Restart is the engine's to do for `name`: not a doze stack's container.
    pub(crate) fn restartable(&self, name: &str) -> bool {
        self.hub.stack_route(Ask::Stop, name).is_none()
    }
}
