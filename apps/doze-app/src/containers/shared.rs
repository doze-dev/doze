//! What the Containers tab does with a container several stacks share: its page is opened by its image
//! ([`doze_desk::shared::is_key`]), and every act is asked of doze's own daemon for them, one narrow function each
//! (`doze_desk::Hub::shared_act`, `shared_forget`), off the UI thread. One that closes connections, or deletes, asks
//! first and names the stacks that use it. The page is drawn by `shared_page`.

use doze_desk::act::Dialog;
use doze_desk::containers::{ListGroup, order};
use doze_desk::pulse::{Once, Recent};
use doze_desk::shared::{self, PartAt, Shared, SharedAct, SharedPage};
use gpui::Context;

use super::{ContainersEvent, ContainersView, PageTab, Shown};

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
    pub(crate) image: String,
    pub(crate) act: SharedAct,
}

impl Doing {
    /// `sleeping…`, as a row and the page's head say it.
    pub(crate) fn word(&self) -> &'static str {
        match self.act {
            SharedAct::Sleep => "sleeping…",
            SharedAct::Wake | SharedAct::On => "waking…",
            SharedAct::Restart => "restarting…",
            SharedAct::Off => "turning off…",
            SharedAct::Reset => "resetting…",
        }
    }
}

impl ContainersView {
    /// The page of the shared container `image`, while there is one.
    pub(super) fn shared_model(&self, image: &str) -> Option<SharedShown> {
        let s = shared::find(&self.shared, image)?;
        let now = self.hub.now();
        let (owner, stacks) = (self.hub.sharing(), self.hub.stacks());
        let activity =
            Once::new(owner.as_ref(), &stacks).activity(&s.block, now, crate::instance::zone());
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
            .and_then(|s| shared::engine_name(&self.state, &s.block))
            .unwrap_or_else(|| open.to_owned())
    }

    /// The row a page is opened from: what it is called on the list.
    pub(super) fn row_name(&self, open: &str) -> String {
        shared::find(&self.shared, open)
            .filter(|_| shared::is_key(open))
            .map_or_else(|| open.to_owned(), |s| s.name.clone())
    }

    /// The act under way on `image`.
    pub(super) fn shared_doing(&self, image: &str) -> Option<&Doing> {
        self.shared_acts.iter().find(|d| d.image == image)
    }

    /// What can be asked of it now, the head's buttons first, then what the ⋯ holds.
    pub(super) fn shared_offers(&self, image: &str) -> Vec<SharedAct> {
        let Some(s) = shared::find(&self.shared, image) else {
            return Vec::new();
        };
        let p = shared::page(s, self.hub.now(), None);
        p.verbs.into_iter().chain(p.menu).collect()
    }

    fn found(&self, image: &str) -> Option<Shared> {
        shared::find(&self.shared, image).cloned()
    }

    /// `act` on the shared container `image`, as its button, its row or a key asks: the question first when somebody
    /// is connected or data goes; not at all when its state has no such act.
    pub(crate) fn shared_press(&mut self, image: &str, act: SharedAct, cx: &mut Context<Self>) {
        let Some(s) = self.found(image) else {
            return;
        };
        self.menu = None;
        if !self.shared_offers(image).contains(&act) {
            let word = s.words();
            let look = doze_display::look(&word).word();
            self.say(format!("{} is {look}.", s.name), cx);
            return;
        }
        let ask = match act {
            SharedAct::Reset => Some(shared::reset_all_dialog(&s)),
            SharedAct::Sleep | SharedAct::Restart | SharedAct::Off => {
                Some(shared::sleep_dialog(&s, act)).filter(|d| d.needed)
            }
            SharedAct::Wake | SharedAct::On => None,
        };
        match ask {
            Some(d) => cx.emit(ContainersEvent::Ask(Box::new(d))),
            None => self.shared_run(image, act, cx),
        }
    }

    /// Delete data…: the part of the stack in `dir`, whose folder is gone. The question first.
    pub(crate) fn shared_delete(&mut self, image: &str, dir: &str, cx: &mut Context<Self>) {
        if let Some(d) = self.forget_question(image, dir) {
            cx.emit(ContainersEvent::Ask(Box::new(d)));
        }
    }

    fn forget_question(&self, image: &str, dir: &str) -> Option<Dialog> {
        let s = self.found(image)?;
        let u = s.users.iter().find(|u| u.dir == dir)?;
        Some(shared::forget_dialog(&s, u))
    }

    /// A question's answer: the act its button names, on what it was asked about.
    pub(crate) fn shared_chosen(&mut self, word: &str, targets: &[String], cx: &mut Context<Self>) {
        let Some(target) = targets.first() else {
            return;
        };
        if let Some(act) = SharedAct::of(word) {
            self.shared_run(target, act, cx);
        } else if word == shared::FORGET {
            self.forget(target, cx);
        }
    }

    fn shared_run(&mut self, image: &str, act: SharedAct, cx: &mut Context<Self>) {
        // One at a time: pressed again while it is under way, it asks nothing more.
        if self.shared_doing(image).is_some() {
            return;
        }
        self.shared_acts.push(Doing {
            image: image.to_owned(),
            act,
        });
        cx.notify();
        let (hub, image) = (self.hub.clone(), image.to_owned());
        cx.spawn(async move |this, cx| {
            let at = image.clone();
            let asked = cx
                .background_executor()
                .spawn(async move { hub.shared_act(&at, act) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.shared_acts.retain(|d| d.image != image);
                if let Err(e) = asked {
                    let name = v.row_name(&image);
                    let why = doze_display::humanise(&e.to_string()).to_owned();
                    v.fail(format!("{} {name} failed: {why}", act.word()), cx);
                }
                v.hub.refresh();
                v.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn forget(&mut self, dir: &str, cx: &mut Context<Self>) {
        // The question was asked on the page of the container open now.
        let Some((s, u)) = self.open.as_deref().and_then(|i| {
            let s = self.found(i)?;
            let u = s.users.iter().find(|u| u.dir == dir)?.clone();
            Some((s, u))
        }) else {
            return;
        };
        let at = PartAt {
            image: s.image,
            stack: u.stack.clone(),
            dir: u.dir,
        };
        let hub = self.hub.clone();
        cx.spawn(async move |this, cx| {
            let asked = cx
                .background_executor()
                .spawn(async move { hub.shared_forget(&at) })
                .await;
            let _ = this.update(cx, |v, cx| {
                match asked {
                    Ok(()) => v.say(format!("deleted {}’s data", u.stack), cx),
                    Err(e) => {
                        let why = doze_display::humanise(&e.to_string()).to_owned();
                        v.fail(format!("deleting {}’s data failed: {why}", u.stack), cx);
                    }
                }
                v.hub.refresh();
                v.refresh(cx);
            });
        })
        .detach();
    }

    /// The shared container open now.
    pub(super) fn shared_open(&self) -> Option<&str> {
        match (&self.shown, self.open.as_deref()) {
            (Shown::Shared(_), Some(image)) => Some(image),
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
        if let Some(d) = acts.iter().find(|d| d.image == r.shared) {
            r.doing = d.word();
        }
    }
}
