//! Needs you on Home. With items, they lead the page: each with what it is, where, the program's own line quoted
//! when it has one, its first fix as the primary button and its second beside it (the fixes do what the bell's do:
//! `Root::fix_item`). With none: "Nothing needs you", and the machine's checks as chips, docker among them.

use doze_desk::attention::{FixKind, Item};
use doze_desk::pulse::{Chip, Need};
use gpui::{Context, IntoElement, div, prelude::*, px};

use super::page::{SIDE, frame, ink};
use super::{LibraryEvent, LibraryView};
use crate::kit::{Btn, btn, s};
use crate::theme::{Tokens, alpha, ty};
use crate::widgets::Mono as _;

/// How many items Home lists before it points at the bell.
const SHOWN: usize = 5;

fn nowrap(d: gpui::Div) -> gpui::Div {
    d.min_w_0()
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
}

fn mark(t: &Tokens, red: bool, glyph: &'static str) -> gpui::Div {
    let c = if red { t.bad } else { t.warn };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(24.))
        .rounded_full()
        .bg(alpha(c, 0.15))
        .text_color(c)
        .font_weight(ty::SEMIBOLD)
        .child(glyph)
}

/// What it is, where, and the program's own line quoted when it has one.
fn words(t: &Tokens, need: &Need) -> gpui::Div {
    let it = &need.item;
    let mut words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(4.))
        .child(
            nowrap(div())
                .text_size(px(ty::MD_UP))
                .font_weight(ty::MEDIUM)
                .text_color(t.bright)
                .child(s(&it.title)),
        );
    let place = if it.stack.is_empty() {
        String::new()
    } else {
        it.stack.clone()
    };
    if it.mono && !it.detail.is_empty() {
        if !place.is_empty() {
            words = words.child(nowrap(div()).text_color(t.dim).child(s(&place)));
        }
        words = words.child(quoted(t, &it.detail));
    } else {
        let said = match (place.is_empty(), it.detail.is_empty()) {
            (true, _) => it.detail.clone(),
            (false, true) => place,
            (false, false) => format!("{place} · {}", it.detail),
        };
        if !said.is_empty() {
            words = words.child(
                div()
                    .text_color(t.dim)
                    .line_height(px(ty::LH_19))
                    .child(s(&said)),
            );
        }
    }
    words
}

/// A line as the program wrote it, in the mono face on a well.
fn quoted(t: &Tokens, line: &str) -> gpui::Div {
    nowrap(div())
        .mt(px(2.))
        .mono_face()
        .text_size(px(ty::SM))
        .text_color(t.text)
        .bg(t.well)
        .border_1()
        .border_color(t.line)
        .rounded(px(6.))
        .px(px(10.))
        .py(px(6.))
        .child(s(line))
}

/// A press that hands the item and the fix to the window.
fn press(
    it: &Item,
    f: doze_desk::attention::Fix,
    cx: &mut Context<LibraryView>,
) -> crate::kit::Click {
    let (item, fix) = (Box::new(it.clone()), Box::new(f));
    let e = cx.entity();
    Box::new(move |_, _, cx| {
        let (item, fix) = (item.clone(), fix.clone());
        e.update(cx, |_, cx| cx.emit(LibraryEvent::Fix(item, fix)));
    })
}

/// The first fix as the primary button, the second beside it; Show when it has no fix.
fn buttons(t: &Tokens, i: usize, it: &Item, cx: &mut Context<LibraryView>) -> gpui::Div {
    let mut buttons = div().flex().flex_none().gap(px(8.));
    let mut fixes: Vec<_> = it.fixes.iter().collect();
    fixes.sort_by_key(|f| !f.primary);
    for (j, f) in fixes.into_iter().take(2).enumerate() {
        let kind = if j == 0 { Btn::Primary } else { Btn::Plain };
        let click = press(it, f.clone(), cx);
        buttons = buttons.child(btn(
            t,
            ("needs-fix", i * 2 + j),
            &f.label,
            "",
            kind,
            Some(click),
        ));
    }
    if it.fixes.is_empty() && it.show.is_some() {
        let show = doze_desk::attention::Fix {
            label: "Show".into(),
            kind: FixKind::Show,
            ..doze_desk::attention::Fix::default()
        };
        let click = press(it, show, cx);
        buttons = buttons.child(btn(
            t,
            ("needs-show", i),
            "Show",
            "",
            Btn::Plain,
            Some(click),
        ));
    }
    buttons
}

fn item(t: &Tokens, i: usize, need: &Need, cx: &mut Context<LibraryView>) -> impl IntoElement {
    let it = &need.item;
    let top = div()
        .flex()
        .items_center()
        .gap(px(16.))
        .child(mark(t, it.red, "!"))
        .child(words(t, need))
        .child(buttons(t, i, it, cx));
    // The program's own line under the row, as wide as the card: its end (a port, a path) is what names the problem.
    frame(t)
        .gap(px(10.))
        .px(px(20.))
        .py(px(16.))
        .child(top)
        .children(
            need.quote
                .as_ref()
                .map(|q| div().pl(px(40.)).child(quoted(t, q))),
        )
}

/// The items, leading the page.
pub(super) fn lead(t: &Tokens, items: &[Need], cx: &mut Context<LibraryView>) -> impl IntoElement {
    let more = items.len().saturating_sub(SHOWN);
    let mut list = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .px(px(SIDE))
        .pt(px(24.));
    for (i, it) in items.iter().take(SHOWN).enumerate() {
        list = list.child(item(t, i, it, cx));
    }
    let list = list.when(more > 0, |d| {
        d.child(
            div()
                .text_color(t.dim)
                .child(s(&format!("and {more} more in Needs you (⌘⇧N)"))),
        )
    });
    crate::motion::settle("home-needs", list, 180)
}

/// Nothing needs the person: the calm card and the checks.
pub(super) fn calm(t: &Tokens, chips: &[Chip]) -> impl IntoElement {
    frame(t)
        .gap(px(12.))
        .px(px(20.))
        .py(px(18.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(22.))
                        .rounded_full()
                        .bg(alpha(t.good, 0.15))
                        .text_color(t.good)
                        .child("✓"),
                )
                .child(
                    div()
                        .text_size(px(ty::MD_UP))
                        .font_weight(ty::SEMIBOLD)
                        .text_color(t.bright)
                        .child("Nothing needs you"),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .children(chips.iter().map(|c| {
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(6.))
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(t.line)
                        .text_color(t.dim)
                        .whitespace_nowrap()
                        .child(div().size(px(7.)).rounded_full().bg(ink(t, c.tone)))
                        .child(s(&c.text))
                })),
        )
}
