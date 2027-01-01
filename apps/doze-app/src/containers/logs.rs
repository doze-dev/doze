//! A container's Logs tab: the log the engine keeps (read without waking it), with find, a level filter that says it
//! is a guess, and Copy of the lines shown as written. The page's head and the card's toolbar stay put; only the lines
//! scroll, in a virtualised list that fills the window's height, each line wrapping under its text with the time hung
//! to its left. At the end the list keeps the newest line in view; scrolled away it stays put, and the line under the
//! lines (the instance logs' own, `crate::logs::tail`) offers the way back.

use std::rc::Rc;

use doze_containers_view::logs::stamped;
use doze_desk::containers::logs::{GUESSED, Level, copied, shown};
use gpui::{
    AppContext as _, Context, Entity, FollowMode, IntoElement, ListAlignment, ListState, Window,
    div, list, prelude::*, px,
};
use gpui_component::input::{Input, InputEvent, InputState};

use super::ContainersView;
use crate::instance::ui::{button, card, heading};
use crate::kit::{flip_copied, mono, s, says_copied};
use crate::logs::tail;
use crate::theme::{Tokens, ty};
use crate::widgets::{framed_input, seg};

/// The Logs tab's own state: the find box, the level, and the list of the lines shown with what chose them.
pub(crate) struct LogPane {
    pub(crate) find: Option<Entity<InputState>>,
    pub(crate) level: Level,
    pub(crate) list: ListState,
    /// The lines shown, as kept.
    pub(crate) shown: Rc<[String]>,
    /// What chose them: whose log, its length and last line, the words found, the level.
    from: (String, usize, Option<String>, String, Level),
}

impl Default for LogPane {
    fn default() -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(400.));
        list.set_follow_mode(FollowMode::Tail);
        LogPane {
            find: None,
            level: Level::All,
            list,
            shown: Rc::from(Vec::new()),
            from: (String::new(), 0, None, String::new(), Level::All),
        }
    }
}

impl LogPane {
    /// Whether the newest line is in view (the list follows the end, or sits at it).
    pub(crate) fn at_end(&self) -> bool {
        self.list.is_following_tail() || self.list.is_scrolled_to_end() == Some(true)
    }

    /// Back to the newest line, following again.
    pub(crate) fn jump(&self) {
        self.list.set_follow_mode(FollowMode::Tail);
    }

    /// Chooses the lines again when what chooses them changed. A new question (another container, other words, another
    /// level) starts at the end, so the newest match is in view; the same question over a fresh read keeps the place.
    fn choose(&mut self, who: &str, lines: &[String], find: &str, level: Level) {
        let from = (
            who.to_owned(),
            lines.len(),
            lines.last().cloned(),
            find.to_owned(),
            level,
        );
        if from == self.from {
            return;
        }
        let asked_again = from.0 != self.from.0 || from.3 != self.from.3 || from.4 != self.from.4;
        let (stay, top) = (
            !asked_again && !self.at_end(),
            self.list.logical_scroll_top(),
        );
        self.shown = shown(lines, find, level).into_iter().cloned().collect();
        self.from = from;
        self.list.reset(self.shown.len());
        if stay {
            self.list.scroll_to(top);
        } else {
            self.jump();
        }
    }
}

impl ContainersView {
    /// The Logs tab made ready to draw: the find box the first time it shows, the lines chosen again if what chooses
    /// them changed.
    pub(super) fn ready_logs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.logs.find.is_none() {
            let i = cx.new(|cx| InputState::new(window, cx).placeholder("Find in the log"));
            cx.subscribe(&i, |_: &mut ContainersView, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            self.logs.find = Some(i);
        }
        let find = self.find_text(cx);
        let who = self.open.clone().unwrap_or_default();
        let lines: &[String] = match &self.log {
            Some((w, l)) if *w == who => &l.lines,
            _ => &[],
        };
        let level = self.logs.level;
        self.logs.choose(&who, lines, &find, level);
    }

    /// What is said where the open container's log is not read yet: nothing for a moment, as most are read by then.
    pub(super) fn log_reading(&self) -> &'static str {
        match &self.reading_log {
            Some((_, Some(_))) => "\u{a0}",
            _ => "reading…",
        }
    }

    fn find_text(&self, cx: &gpui::App) -> String {
        self.logs
            .find
            .as_ref()
            .map(|i| i.read(cx).value().to_string())
            .unwrap_or_default()
    }
}

fn levels(t: &Tokens, on: Level, cx: &mut Context<ContainersView>) -> impl IntoElement {
    let items = Level::ALL
        .into_iter()
        .map(|l| {
            let e = cx.entity();
            let click: crate::kit::Click = Box::new(move |_, _, cx| {
                e.update(cx, |v, cx| {
                    v.logs.level = l;
                    cx.notify();
                });
            });
            (
                div().child(l.word()).into_any_element(),
                l == on,
                Some(click),
            )
        })
        .collect();
    seg(t, "ct-log-level", 10., items)
}

/// A kept line as drawn: the time the engine stamped on it, in the person's zone (`zone`, seconds east of UTC),
/// dim, then what the container wrote; a line with no stamp is drawn whole.
pub(super) fn stamped_line(
    t: &Tokens,
    raw: &str,
    zone: i32,
    color: gpui::Hsla,
) -> gpui::AnyElement {
    match stamped(raw, Some(zone)) {
        (Some(time), text) => div()
            .flex()
            .gap(px(10.))
            .child(mono(time, ty::SM, t.dim).flex_none())
            .child(mono(text.to_owned(), ty::SM, color).min_w_0())
            .into_any_element(),
        (None, text) => mono(text.to_owned(), ty::SM, color).into_any_element(),
    }
}

/// The toolbar: find, the level, what the level is, Copy of the lines shown.
fn bar(t: &Tokens, v: &ContainersView, cx: &mut Context<ContainersView>) -> gpui::Div {
    let copied_now = says_copied("ct-log-copy", cx);
    let mut bar = div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .debug_selector(|| tail::TOOLBAR.to_owned());
    if let Some(i) = &v.logs.find {
        bar = bar.child(div().w(px(260.)).flex_shrink_0().child(framed_input(
            t,
            "ct-log-find",
            false,
            Input::new(i),
        )));
    }
    bar.child(levels(t, v.logs.level, cx))
        .child(
            // In a narrow window the note and Copy go to a second row; the find box keeps its width.
            div()
                .flex_1()
                .min_w(px(280.))
                .text_size(px(ty::XS))
                .text_color(t.dim)
                .child(GUESSED),
        )
        .child(
            button(
                t,
                "ct-log-copy",
                if copied_now { "Copied" } else { "Copy" },
                "",
                false,
            )
            .on_click(cx.listener(|v, _, _, cx| {
                let text = copied(&v.logs.shown.iter().collect::<Vec<_>>());
                crate::outward::copy(cx, &text);
                flip_copied("ct-log-copy", cx);
            })),
        )
}

/// The lines, virtualised, each wrapping under its text; or what there is instead.
fn lines(t: &Tokens, v: &ContainersView, name: &str) -> gpui::AnyElement {
    let said = |words: gpui::SharedString| {
        div()
            .flex_1()
            .text_color(t.dim)
            .child(words)
            .into_any_element()
    };
    match &v.log {
        Some((who, read)) if who == name && v.logs.shown.is_empty() => {
            said(if read.lines.is_empty() {
                s(read.nothing())
            } else {
                "No line matches.".into()
            })
        }
        Some((who, _)) if who == name => {
            let (t, zone, rows) = (*t, crate::instance::ui::zone().0, v.logs.shown.clone());
            list(v.logs.list.clone(), move |ix, _, _| match rows.get(ix) {
                Some(l) => div()
                    .pb(px(4.))
                    .child(stamped_line(&t, l, zone, t.text))
                    .into_any_element(),
                None => div().into_any_element(),
            })
            .flex_1()
            .min_h_0()
            .into_any_element()
        }
        _ => said(v.log_reading().into()),
    }
}

/// Said over the lines when they are not all: the rest could not be read.
fn not_all(t: &Tokens, v: &ContainersView, name: &str) -> Option<gpui::Div> {
    let (who, read) = v.log.as_ref()?;
    let why = read
        .unread
        .as_ref()
        .filter(|_| who == name && !read.lines.is_empty())?;
    Some(
        div()
            .flex_none()
            .text_size(px(ty::SM))
            .text_color(t.warn)
            .child(s(why)),
    )
}

/// The tab: a card filling the page's height, its heading and toolbar fixed, the lines scrolling under them.
pub(super) fn tab(
    t: &Tokens,
    v: &ContainersView,
    name: &str,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let at_end = v.logs.at_end();
    let cap = tail::cap(
        t,
        (at_end, false),
        cx.listener(|v, _, _, cx| {
            v.logs.jump();
            cx.notify();
        }),
    )
    .mx(px(-16.))
    .mb(px(-14.));
    card(t)
        .flex_1()
        .min_h_0()
        .child(
            heading(
                t,
                "Logs",
                Some("the log the engine keeps · reading it wakes nothing"),
            )
            .flex_none(),
        )
        .child(bar(t, v, cx))
        .children(not_all(t, v, name))
        .child(lines(t, v, name))
        .child(cap)
}
