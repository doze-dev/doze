//! A container's Logs tab: the log the engine keeps (read without waking it), with find, a level filter that says it
//! is a guess, and Copy of the lines shown as written.

use doze_containers_view::logs::stamped;
use doze_desk::containers::logs::{GUESSED, Level, copied, shown};
use gpui::{AppContext as _, Context, IntoElement, Window, div, prelude::*, px};
use gpui_component::input::{Input, InputEvent, InputState};

use super::ContainersView;
use crate::instance::ui::{button, card, heading};
use crate::kit::{flip_copied, mono, s, says_copied};
use crate::theme::{Tokens, ty};
use crate::widgets::{framed_input, seg};

impl ContainersView {
    /// The find box, made the first time the Logs tab shows.
    pub(super) fn ensure_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.log_find.is_some() {
            return;
        }
        let i = cx.new(|cx| InputState::new(window, cx).placeholder("Find in the log"));
        cx.subscribe(&i, |_: &mut ContainersView, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        self.log_find = Some(i);
    }

    fn find_text(&self, cx: &gpui::App) -> String {
        self.log_find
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
                    v.log_level = l;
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

/// The tab.
pub(super) fn tab(
    t: &Tokens,
    v: &ContainersView,
    name: &str,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let find = v.find_text(cx);
    let lines: &[String] = match &v.log {
        Some((who, Ok(l))) if who == name => l,
        _ => &[],
    };
    let showing = shown(lines, &find, v.log_level);
    let text = copied(&showing);
    let copied_now = says_copied("ct-log-copy", cx);
    let mut bar = div().flex().items_center().gap(px(10.));
    if let Some(i) = &v.log_find {
        bar = bar.child(div().w(px(260.)).child(framed_input(
            t,
            "ct-log-find",
            false,
            Input::new(i),
        )));
    }
    let bar = bar
        .child(levels(t, v.log_level, cx))
        .child(
            div()
                .flex_1()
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
            .on_click(cx.listener(move |_, _, _, cx| {
                crate::outward::copy(cx, &text);
                flip_copied("ct-log-copy", cx);
            })),
        );
    let body = match &v.log {
        Some((who, Err(why))) if who == name => div().text_color(t.dim).child(s(why)),
        Some((who, _)) if who == name && showing.is_empty() => {
            div().text_color(t.dim).child(if lines.is_empty() {
                "Nothing written yet."
            } else {
                "No line matches."
            })
        }
        Some((who, _)) if who == name => {
            let zone = crate::instance::ui::zone().0;
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(showing.iter().map(|l| stamped_line(t, l, zone, t.text)))
        }
        _ => div().text_color(t.dim).child("reading…"),
    };
    card(t)
        .child(heading(
            t,
            "Logs",
            Some("the log the engine keeps · reading it wakes nothing"),
        ))
        .child(bar)
        .child(body)
}
