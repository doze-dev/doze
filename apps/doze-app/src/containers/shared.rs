//! What the Containers tab does with a container several stacks share: its page is opened by its key
//! ([`doze_desk::shared::is_key`]), and every act is asked of doze's own daemon for them, by one narrow function
//! (`doze_desk::Hub::shared_act`), off the UI thread. One that closes connections, or deletes, asks
//! first and names the stacks that use it. The page is drawn by `shared_page`.

use doze_containers_view::shared::Agreed;
use doze_desk::containers::{ListGroup, order};
use doze_desk::pulse::{Once, Recent};
use doze_desk::shared::{self, Shared, SharedAct, SharedPage};
use gpui::Context;

use super::{ContainersEvent, ContainersView, PageTab, Shown};
use crate::aside::Aside as _;

/// The page of one, and the list beside it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SharedShown {
    pub(crate) page: SharedPage,
    /// What happened to it, newest first.
    pub(crate) activity: Vec<Recent>,
    /// Every container there is, by group.
    pub(crate) side: Vec<ListGroup>,
}

/// An act on a shared container, asked and not answered yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Doing {
    pub(crate) key: String,
    pub(crate) act: SharedAct,
    /// Only what it would delete is asked so far.
    pub(crate) looking: bool,
}

impl Doing {
    /// `sleeping…`, as a row and the page's head say it.
    pub(crate) fn word(&self) -> &'static str {
        match self.act {
            _ if self.looking => "looking…",
            SharedAct::Sleep => "sleeping…",
            SharedAct::Wake | SharedAct::On => "waking…",
            SharedAct::Start => "starting…",
            SharedAct::Restart => "restarting…",
            SharedAct::Off => "turning off…",
            SharedAct::Reset => "resetting…",
            SharedAct::Delete => "deleting…",
        }
    }
}

impl ContainersView {
    /// The page of the shared container `key`, while there is one.
    pub(super) fn shared_model(&self, key: &str) -> Option<SharedShown> {
        let s = shared::find(&self.shared, key)?;
        let now = self.hub.now();
        let (owner, stacks) = (self.hub.sharing(), self.hub.stacks());
        let activity = Once::new(owner.as_ref(), &stacks, &self.state.containers).activity(
            &s.name,
            now,
            crate::instance::zone(),
        );
        let by = (None, order::Sort::default());
        let ms = self.hub.now_ms();
        let mut p = order::arrange(
            doze_desk::containers::containers(&self.state, true, ms),
            &self.state,
            by,
            ms,
        );
        shared::lead(&mut p, &self.shared, &self.state, by, now);
        Some(SharedShown {
            page: shared::page(s, now, doze_display::home().as_deref()),
            activity,
            side: p.groups,
        })
    }

    /// Whose log the engine keeps for what is open: a shared container's own name there.
    pub(super) fn log_name(&self, open: &str) -> String {
        shared::find(&self.shared, open)
            .filter(|_| shared::is_key(open))
            .and_then(|s| shared::engine_name(&self.state, &s.name))
            .unwrap_or_else(|| open.to_owned())
    }

    /// The row a page is opened from: what it is called on the list.
    pub(super) fn row_name(&self, open: &str) -> String {
        shared::find(&self.shared, open)
            .filter(|_| shared::is_key(open))
            .map_or_else(|| open.to_owned(), |s| s.name.clone())
    }

    /// The act under way on `key`.
    pub(super) fn shared_doing(&self, key: &str) -> Option<&Doing> {
        self.shared_acts.iter().find(|d| d.key == key)
    }

    /// What can be asked of it now, the head's buttons first, then what the ⋯ holds.
    pub(super) fn shared_offers(&self, key: &str) -> Vec<SharedAct> {
        let Some(s) = shared::find(&self.shared, key) else {
            return Vec::new();
        };
        let p = shared::page(s, self.hub.now(), None);
        p.verbs.into_iter().chain(p.menu).collect()
    }

    fn found(&self, key: &str) -> Option<Shared> {
        shared::find(&self.shared, key).cloned()
    }

    /// `act` on the shared container `key`, as its button, its row or a key asks: the question first when somebody
    /// is connected or data goes; not at all when its state has no such act.
    pub(crate) fn shared_press(&mut self, key: &str, act: SharedAct, cx: &mut Context<Self>) {
        let Some(s) = self.found(key) else {
            return;
        };
        self.menu = None;
        if !self.shared_offers(key).contains(&act) {
            let word = s.words();
            let look = doze_display::look(&word).word();
            self.say(format!("{} is {look}.", s.name), cx);
            return;
        }
        let ask = match act {
            SharedAct::Delete if !s.unwritten().is_empty() => {
                shared::let_go_dialog(&s, doze_display::home().as_deref())
            }
            SharedAct::Reset | SharedAct::Delete => {
                self.shared_look(key, act, Vec::new(), cx);
                return;
            }
            SharedAct::Sleep | SharedAct::Restart | SharedAct::Off => {
                Some(shared::sleep_dialog(&s, act)).filter(|d| d.needed)
            }
            SharedAct::Wake | SharedAct::Start | SharedAct::On => None,
        };
        match ask {
            Some(d) => cx.emit(ContainersEvent::Ask(Box::new(d))),
            None => self.shared_run(key, act, Agreed::default(), cx),
        }
    }

    /// Asks its daemon what `act` would delete, then the person, by those names; when it would delete nothing now, that
    /// is said and nothing is asked. `lets_go`: the folders of the projects that a person let go of already.
    fn shared_look(
        &mut self,
        key: &str,
        act: SharedAct,
        lets_go: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.shared_begin(key, act, true, cx) {
            return;
        }
        let (hub, key) = (self.hub.clone(), key.to_owned());
        cx.spawn(async move |this, cx| {
            let at = key.clone();
            let plan = cx
                .background_executor()
                .aside(move || hub.shared_reset_plan(&at))
                .await;
            let _ = this.update(cx, |v, cx| {
                v.shared_acts.retain(|d| d.key != key);
                v.refresh(cx);
                cx.notify();
                match (plan, v.found(&key)) {
                    (Ok(plan), Some(s)) => {
                        let d = if act == SharedAct::Reset {
                            shared::reset_dialog(&s, &plan)
                        } else {
                            shared::delete_dialog(&s, &plan, &lets_go)
                        };
                        if d.needed {
                            cx.emit(ContainersEvent::Ask(Box::new(d)));
                        } else {
                            v.fail(format!("{} is in use again.", s.name), cx);
                        }
                    }
                    (Err(e), _) => {
                        let why = doze_display::humanise(&e.to_string()).to_owned();
                        v.fail(why, cx);
                    }
                    (Ok(_), None) => {}
                }
            });
        })
        .detach();
    }

    /// Marks `act` as under way on `key`; `false` while something is: pressed again, it asks nothing more.
    fn shared_begin(
        &mut self,
        key: &str,
        act: SharedAct,
        looking: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.shared_doing(key).is_some() {
            return false;
        }
        self.shared_acts.push(Doing {
            key: key.to_owned(),
            act,
            looking,
        });
        cx.notify();
        true
    }

    /// A question's answer: the act its button names, on what it was asked about (the shared container, then the folders of
    /// the projects to let go of), and what may be deleted.
    pub(crate) fn shared_chosen(
        &mut self,
        word: &str,
        targets: &[String],
        agreed: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let Some((target, lets_go)) = targets.split_first() else {
            return;
        };
        let lets_go = lets_go.to_vec();
        if word == shared::LET_GO {
            self.shared_look(target, SharedAct::Delete, lets_go, cx);
        } else if let Some(act) = SharedAct::of(word) {
            let agreed = Agreed {
                loses: agreed,
                lets_go,
            };
            self.shared_run(target, act, agreed, cx);
        }
    }

    fn shared_run(&mut self, key: &str, act: SharedAct, agreed: Agreed, cx: &mut Context<Self>) {
        if !self.shared_begin(key, act, false, cx) {
            return;
        }
        let (hub, key) = (self.hub.clone(), key.to_owned());
        cx.spawn(async move |this, cx| {
            let at = key.clone();
            let asked = cx
                .background_executor()
                .aside(move || {
                    let did = hub.shared_act(&at, act, &agreed);
                    hub.refresh();
                    did
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.shared_acts.retain(|d| d.key != key);
                match asked {
                    Ok(Some(did)) => v.say(did, cx),
                    Ok(None) => {}
                    Err(doze_desk::Error::StillRunning(said)) => v.say(said, cx),
                    Err(e) => {
                        let name = v.row_name(&key);
                        let why = doze_display::humanise(&e.to_string()).to_owned();
                        v.fail(format!("{} {name} failed: {why}", act.word()), cx);
                    }
                }
                v.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The shared container open now.
    pub(super) fn shared_open(&self) -> Option<&str> {
        match (&self.shown, self.open.as_deref()) {
            (Shown::Shared(_), Some(key)) => Some(key),
            _ => None,
        }
    }

    /// `l` on its page: its Logs tab.
    pub(super) fn shared_logs(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.shared_open().is_some();
        if open {
            self.set_tab(PageTab::Logs, cx);
        }
        open
    }
}

/// Says on each shared row what is under way on it.
pub(super) fn marks(groups: &mut [ListGroup], acts: &[Doing]) {
    for r in groups.iter_mut().flat_map(|g| g.rows.iter_mut()) {
        if let Some(d) = acts.iter().find(|d| d.key == r.shared) {
            r.doing = d.word();
        }
    }
}
