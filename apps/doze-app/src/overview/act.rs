//! The stack page's verbs (Go `overview.tsx`: `Switch`, `toggle`, the head's switch, the keys): a row's switch wakes,
//! sleeps (asking when in use) or turns a service back on; a task's button runs it; a stopped stack's row starts the
//! stack with that one; the head's switch is Up as last time or Down. `w`, `s`, `r`, `p` act on the selected row, `u`
//! and `c` start a stopped stack; `s` with no service selected, or the head's moon, puts every service to sleep. A busy
//! stack says so in place, in the head's status line and on the row it was asked from, never by pushing the page
//! down; a failed action is a banner over the strip, kept until dismissed or tried again ([`banners`]).

use doze_control::Verb;
use doze_desk::act::{Busy, Failure, StackAction};
use gpui::{AnyElement, Context, div, prelude::*, px};

use super::{OverviewView, View, all_rows};
use crate::kit::{Btn, btn, s};
use crate::theme::{Tokens, mix, ty};
use crate::widgets::Mono as _;

impl OverviewView {
    fn acts(
        &self,
        cx: &gpui::App,
    ) -> Option<(gpui::Entity<crate::act::Acts>, doze_desk::StackKey)> {
        Some((crate::act::acts(cx)?, self.key.clone()?))
    }

    /// What the stack shown is busy doing, and its last failed action.
    pub(super) fn busy(&self, cx: &gpui::App) -> (Option<Busy>, Option<Failure>) {
        let Some((a, k)) = self.acts(cx) else {
            return (None, None);
        };
        let a = a.read(cx);
        (a.busy_of(&k), a.failed.get(&k).cloned())
    }

    /// What the stack shown is busy doing once it has been for a moment (what the words and spinners say), the
    /// services its action was asked to start by name, and whether every service is being put to sleep.
    pub(super) fn busy_shown(&self, cx: &gpui::App) -> (Option<Busy>, Vec<String>, bool) {
        let Some((a, k)) = self.acts(cx) else {
            return (None, Vec::new(), false);
        };
        let a = a.read(cx);
        (a.busy_shown(&k), a.touched(&k).to_vec(), a.sleeping_all(&k))
    }

    /// Wake everything in the stack shown (the button over the services' switches, when all are asleep).
    pub(crate) fn wake_all(&mut self, cx: &mut Context<Self>) {
        if let Some((a, k)) = self.acts(cx) {
            a.update(cx, |a, cx| a.wake_all(&k, cx));
        }
    }

    /// Every service of the stack shown is being woken.
    pub(super) fn waking_all(&self, cx: &gpui::App) -> bool {
        self.acts(cx)
            .is_some_and(|(a, k)| a.read(cx).waking_all(&k))
    }

    /// Wake all can be pressed: the stack is up and answering, nothing else is in flight, and everything is asleep.
    pub(super) fn can_wake_all(&self, cx: &gpui::App) -> bool {
        let (busy, _) = self.busy(cx);
        let live = self.stack.as_ref().is_some_and(|s| s.link.is_live());
        self.home.running
            && self.home.asleep
            && live
            && busy.is_none()
            && !self.busy_shown(cx).2
            && !self.waking_all(cx)
    }

    /// Sleep everything in the stack shown (the head's moon, its menu, `s` with no service selected).
    pub(crate) fn sleep_all(&mut self, cx: &mut Context<Self>) {
        if let Some((a, k)) = self.acts(cx) {
            a.update(cx, |a, cx| a.sleep_all(&k, cx));
        }
    }

    /// What Sleep all can do now: nothing for a stopped stack; off while the stack is busy, connecting, or already all
    /// asleep; turning while every service goes to sleep.
    pub(super) fn moon(&self, cx: &gpui::App) -> crate::library::menu::Moon {
        use crate::library::menu::Moon;
        let (busy, _) = self.busy(cx);
        let live = self.stack.as_ref().is_some_and(|s| s.link.is_live());
        if !self.home.running {
            Moon::Hidden
        } else if self.busy_shown(cx).2 {
            Moon::Working
        } else if busy.is_some() || !live || self.home.asleep {
            Moon::Off
        } else {
            Moon::Ready
        }
    }

    /// `s`: the selected service to sleep; with none selected, the stack is what is selected, so all of it.
    pub(super) fn sleep_key(&mut self, cx: &mut Context<Self>) {
        if self.selected.is_some() {
            self.selected_verb(Verb::Sleep, cx);
        } else if self.home.running {
            self.sleep_all(cx);
        }
    }

    /// A whole-stack action on the stack shown.
    pub(crate) fn stack_act(&mut self, action: StackAction, cx: &mut Context<Self>) {
        if let Some((a, k)) = self.acts(cx) {
            a.update(cx, |a, cx| a.stack(&k, action, cx));
        }
    }

    /// The word of a start under way, and what it is at as doze said it last, before any service can be listed.
    pub(crate) fn starting(&self, cx: &gpui::App) -> Option<(&'static str, String)> {
        let (a, k) = self.acts(cx)?;
        let a = a.read(cx);
        match a.busy_shown(&k)? {
            Busy::Starting => Some(("Starting", a.says(&k))),
            Busy::Restarting => Some(("Restarting", a.says(&k))),
            Busy::Stopping | Busy::Removing => None,
        }
    }

    /// What ends the action under way, for the head's status line: its words, its hover title, and what it does.
    pub(crate) fn way_out(
        &self,
        cx: &gpui::App,
    ) -> Option<(&'static str, &'static str, StackAction)> {
        use doze_desk::overview::titles;
        let (a, k) = self.acts(cx)?;
        let a = a.read(cx);
        match a.busy_shown(&k)? {
            Busy::Starting => Some(("Stop starting", titles::STOP_STARTING, StackAction::Down)),
            Busy::Restarting => Some(("Stop", titles::STOP_STARTING, StackAction::Down)),
            Busy::Stopping if a.stops_long(&k) => {
                Some(("Stop it now…", titles::STOP_NOW, StackAction::DownNow))
            }
            Busy::Stopping | Busy::Removing => None,
        }
    }

    /// The head's switch: Down when up or on its way there, else Up as last time.
    pub(super) fn flip_stack(&mut self, cx: &mut Context<Self>) {
        if let Some(problem) = self
            .home
            .stopped
            .as_ref()
            .map(|s| s.problem.clone())
            .filter(|p| !p.is_empty())
        {
            self.say(&format!("{}: {problem}", self.home.stack), cx);
            return;
        }
        let starts = self.busy(cx).0.is_some_and(Busy::heading_up);
        let action = if starts || self.home.running {
            StackAction::Down
        } else {
            StackAction::UpLast
        };
        self.stack_act(action, cx);
    }

    /// The start sheet (`c`, or Choose what starts…), for a stopped stack.
    pub(crate) fn choose_start(&mut self, cx: &mut Context<Self>) {
        if self.home.running {
            return;
        }
        if let Some((a, k)) = self.acts(cx) {
            a.update(cx, |a, cx| a.choose_start(&k, cx));
        }
    }

    /// `u`: up as last time, for a stopped stack.
    pub(crate) fn up_last(&mut self, cx: &mut Context<Self>) {
        if !self.home.running {
            self.flip_stack(cx);
        }
    }

    fn verb(&mut self, name: &str, verb: Verb, cx: &mut Context<Self>) {
        if let Some((a, k)) = self.acts(cx) {
            let name = name.to_owned();
            a.update(cx, |a, cx| a.verb(&k, &name, verb, cx));
        }
    }

    /// A row's switch, or its Run (Go `Switch`, `toggle`).
    pub(super) fn toggle_row(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(r) = all_rows(&self.home)
            .into_iter()
            .find(|r| r.name == name)
            .cloned()
        else {
            return;
        };
        if !r.shared.is_empty() {
            // Refused in words, by the one place every verb goes through; nothing to say of a stack that is down.
            if !r.down {
                let v = if r.on { Verb::Sleep } else { Verb::Wake };
                self.verb(name, v, cx);
            }
            return;
        }
        if r.down {
            if r.kind != "task" && !r.off {
                self.stack_act(StackAction::Up(vec![r.name.clone()]), cx);
            }
            return;
        }
        if r.kind == "task" {
            return self.verb(name, Verb::Task, cx);
        }
        if r.paused || r.frozen {
            return;
        }
        let v = if r.off {
            Verb::On
        } else if r.on {
            Verb::Sleep
        } else {
            Verb::Wake
        };
        self.verb(name, v, cx);
    }

    /// Space: the selected row's switch.
    pub(super) fn toggle_selected(&mut self, cx: &mut Context<Self>) {
        // On the Map, a card reached by Tab and not selected yet is the one space acts on (Go flow.tsx).
        let keyed = (self.view == View::Map)
            .then(|| self.map.read(cx).keyed_card())
            .flatten();
        if let Some(n) = keyed.or_else(|| self.selected.clone()) {
            self.toggle_row(&n, cx);
        }
    }

    /// `w`, `s`, `r`, `p` on the selected row, as its page's keys do.
    pub(super) fn selected_verb(&mut self, verb: Verb, cx: &mut Context<Self>) {
        let Some(n) = self.selected.clone() else {
            return;
        };
        let Some(r) = all_rows(&self.home)
            .into_iter()
            .find(|r| r.name == n)
            .cloned()
        else {
            return;
        };
        if r.down || r.paused {
            return;
        }
        let verb = match (verb, r.kind == "task") {
            (Verb::Restart | Verb::Wake, true) => Verb::Task,
            (_, true) => return,
            (Verb::Wake, false) if r.off => Verb::On,
            (v, false) => v,
        };
        self.verb(&n, verb, cx);
    }

    /// Try again after a failed start, or a stop that left something running.
    pub(crate) fn try_again(&mut self, cx: &mut Context<Self>) {
        let (_, f) = self.busy(cx);
        if f.is_some() && !self.home.running {
            let again = match self.still_runs() {
                true => StackAction::Down,
                false => StackAction::UpLast,
            };
            self.stack_act(again, cx);
        }
    }

    /// Stops what its last stop left running.
    pub(super) fn stop_again(&mut self, cx: &mut Context<Self>) {
        if self.still_runs() {
            self.stack_act(StackAction::Down, cx);
        }
    }

    /// Its last stop did not end well.
    pub(super) fn still_runs(&self) -> bool {
        self.stack.as_ref().is_some_and(|s| s.still_runs.is_some())
    }

    /// Asks again what the start was refused for: a shared container changed for the others too, or data left behind.
    fn change_shared(&mut self, cx: &mut Context<Self>) {
        let (_, f) = self.busy(cx);
        if let (Some(f), Some((a, k))) = (f, self.acts(cx)) {
            a.update(cx, |a, cx| a.ask_change(&k, &f, cx));
        }
    }

    /// Puts the failure away.
    pub(crate) fn dismiss_failure(&mut self, cx: &mut Context<Self>) {
        if let Some((a, k)) = self.acts(cx) {
            a.update(cx, |a, cx| a.dismiss_failure(&k, cx));
        }
    }
}

/// What the containers of the stack shown start without since its last up, with how to have it back: until it is put away.
fn without_banner(
    t: &Tokens,
    (stack, all): (&str, &[String]),
    cx: &mut Context<OverviewView>,
) -> AnyElement {
    let title = doze_desk::act::unused_data(stack);
    let dismiss = Box::new(cx.listener(|this, _, _, cx| {
        if let Some((a, k)) = this.acts(cx) {
            a.update(cx, |a, cx| a.dismiss_without(&k, cx));
        }
    }));
    let words = div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .flex_1()
        .min_w_0()
        .child(
            div()
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bright)
                .child(title),
        )
        .children(all.iter().map(|line| {
            div()
                .text_size(px(ty::SM))
                .text_color(t.bright)
                .child(s(line))
        }));
    let dot = div()
        .mt(px(6.))
        .size(px(8.))
        .flex_none()
        .rounded_full()
        .bg(t.warn);
    let away = btn(
        t,
        "without-dismiss",
        "Dismiss",
        "",
        Btn::Quiet,
        Some(dismiss),
    );
    crate::motion::settle(
        "banner-without",
        banner(t, t.warn)
            .child(dot)
            .child(words)
            .child(div().flex_none().child(away)),
        240,
    )
}

fn banner(t: &Tokens, tone: gpui::Hsla) -> gpui::Div {
    div()
        .mx(px(28.))
        .mb(px(12.))
        .flex()
        .items_start()
        .gap(px(12.))
        .px(px(14.))
        .py(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(mix(tone, t.panel, 50.))
        .bg(mix(tone, t.panel, 10.))
}

/// What the stack's last action left to say: its failure, and the data its containers start without, each kept until dismissed or tried again. An action under way is no banner: an
/// insert over the strip pushed the page down and back on every quick up or down, so it is said in place, in the
/// head's status line (`head::status`) and on the row it was asked from.
pub(super) fn banners(
    t: &Tokens,
    v: &OverviewView,
    cx: &mut Context<OverviewView>,
) -> Vec<AnyElement> {
    let (busy, failed) = v.busy(cx);
    if busy.is_some() {
        return Vec::new();
    }
    let without = v
        .acts(cx)
        .and_then(|(a, k)| a.read(cx).without.get(&k).cloned());
    let name = v.stack.as_ref().map_or("", |st| st.name.as_str());
    let mut out = Vec::new();
    out.extend(failed.map(|f| failed_banner(t, v, &f, cx)));
    out.extend(without.map(|all| without_banner(t, (name, &all), cx)));
    out
}

/// The doze.hcl a failure is about, and its file name.
fn failure_file(v: &OverviewView, f: &Failure) -> (String, String) {
    let dir = v
        .stack
        .as_ref()
        .map(|st| st.dir.clone())
        .unwrap_or_default();
    let file = f
        .config
        .as_ref()
        .map_or_else(|| format!("{dir}/doze.hcl"), |c| c.file.clone());
    let name = std::path::Path::new(&file).file_name().map_or_else(
        || "doze.hcl".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    (file, name)
}

/// What doze printed, its last lines, in mono.
fn printed(t: &Tokens, f: &Failure) -> gpui::Div {
    div()
        .mt(px(6.))
        .p(px(10.))
        .rounded(px(8.))
        .bg(t.well)
        .border_1()
        .border_color(t.line)
        .mono_face()
        .text_size(px(ty::XS_UP))
        .line_height(px(ty::LH_17))
        .text_color(t.dim)
        .children(f.lines.iter().rev().take(40).rev().map(|l| {
            div().child(if l.is_empty() {
                " ".to_owned()
            } else {
                l.clone()
            })
        }))
}

/// What was tried, what went wrong (or where doze.hcl is wrong), what doze printed.
/// "What doze printed" is a disclosure, closed at first (Go's `<details>`), so the banner stays short.
fn failure_words(
    t: &Tokens,
    (f, name, open): (&Failure, &str, bool),
    cx: &mut Context<OverviewView>,
) -> gpui::Div {
    let line = f.explained(name);
    let tone = if f.config.is_some() { t.dim } else { t.bright };
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .flex_1()
        .min_w_0()
        .child(
            div()
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bright)
                .child(s(&f.what)),
        )
        .child(div().text_size(px(ty::SM)).text_color(tone).child(line))
        .children(
            f.advice
                .notes
                .iter()
                .map(|n| div().text_size(px(ty::SM)).text_color(t.dim).child(s(n))),
        )
        .when(!f.advice.fix.is_empty(), |d| {
            let fix = format!("What to do: {}", f.advice.fix);
            d.child(div().text_size(px(ty::SM)).text_color(t.bright).child(fix))
        })
        // Go folds what doze printed away only when there is something: no lines, no fold.
        .when(!f.lines.is_empty(), |d| {
            d.child(
                div()
                    .id("fail-printed")
                    .mt(px(4.))
                    .text_size(px(ty::XS_UP))
                    .text_color(t.dim)
                    .cursor_pointer()
                    .hover(|d| d.text_color(t.text))
                    .child(if open {
                        "▾ What doze printed"
                    } else {
                        "▸ What doze printed"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.printed = !this.printed;
                        cx.notify();
                    })),
            )
        })
        .when(open && !f.lines.is_empty(), |d| d.child(printed(t, f)))
}

/// Edit doze.hcl (a mistake in it), Try again (a stopped stack), Copy, Dismiss.
fn failure_acts(
    t: &Tokens,
    (v, f): (&OverviewView, &Failure),
    (file, name): (String, String),
    cx: &mut Context<OverviewView>,
) -> gpui::Div {
    // One row, as Go's banner: the buttons beside the words, not stacked down the edge.
    let mut acts = div().flex().items_center().gap(px(6.)).flex_none();
    if f.config.is_some() {
        let open: crate::kit::Click =
            Box::new(move |_, _, cx| crate::outward::open_url(cx, &format!("file://{file}")));
        acts = acts.child(btn(
            t,
            "fail-edit",
            &format!("Edit {name}"),
            "",
            Btn::Primary,
            Some(open),
        ));
    }
    if f.differs.is_some() || f.leaves.is_some() || f.old_folder.is_some() {
        let change = Box::new(cx.listener(|this, _, _, cx| this.change_shared(cx)));
        let label = match (&f.old_folder, &f.leaves) {
            (Some(_), _) => "Choose the data…",
            (None, Some(_)) => "Start anyway…",
            (None, None) => "Change it for all…",
        };
        acts = acts.child(btn(t, "fail-change", label, "", Btn::Plain, Some(change)));
    }
    if !v.home.running {
        let kind = if f.config.is_some() {
            Btn::Plain
        } else {
            Btn::Primary
        };
        let label = match v.still_runs() {
            true => doze_desk::attention::STOP_AGAIN,
            false => "Try again",
        };
        let again = Box::new(cx.listener(|this, _, _, cx| this.try_again(cx)));
        acts = acts.child(btn(t, "fail-again", label, "", kind, Some(again)));
    }
    let lines = f.lines.join("\n");
    let copy = Box::new(cx.listener(move |this, _, _, cx| {
        crate::outward::copy(cx, &lines);
        this.say(
            &doze_desk::copied::copied(doze_desk::copied::WHAT_IT_SAID),
            cx,
        );
    }));
    let dismiss = Box::new(cx.listener(|this, _, _, cx| this.dismiss_failure(cx)));
    acts = acts.child(btn(t, "fail-copy", "Copy", "", Btn::Quiet, Some(copy)));
    acts.child(btn(
        t,
        "fail-dismiss",
        "Dismiss",
        "",
        Btn::Quiet,
        Some(dismiss),
    ))
}

/// A stack action that did not work, kept on the page until dismissed or tried again (Go `FailedBanner`).
fn failed_banner(
    t: &Tokens,
    v: &OverviewView,
    f: &Failure,
    cx: &mut Context<OverviewView>,
) -> AnyElement {
    let (file, name) = failure_file(v, f);
    let words = failure_words(t, (f, &name, v.printed), cx);
    let acts = failure_acts(t, (v, f), (file, name), cx);
    let dot = div()
        .mt(px(6.))
        .size(px(8.))
        .flex_none()
        .rounded_full()
        .bg(t.bad);
    crate::motion::settle(
        "banner-failed",
        banner(t, t.bad).child(dot).child(words).child(acts),
        240,
    )
}

/// Busy and failed are drawn from acts: the page redraws when they change. A verb in flight changes nothing on the
/// row: its switch and its word move when the daemon says so (Go: the page waits for the next push).
pub(super) fn observe_acts(cx: &mut Context<OverviewView>) {
    let Some(a) = crate::act::acts(cx) else {
        return;
    };
    cx.observe(&a, |this, _, cx| {
        this.refresh(cx);
        cx.notify();
    })
    .detach();
}
