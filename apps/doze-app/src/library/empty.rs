//! Home with nothing yet (`doze_desk::pulse::empty`). The first run is a page of its own: the promise, a few real
//! commands, three ways in, the drop zone, and this Mac's checklist (the window performs its steps:
//! `shell::first_run`). With containers and no stack, the stacks' place says how to add one, in the same cards.

use doze_desk::pulse::empty::{self as words, MacOffer, MacStep, Mark, Way, WayCard};
use gpui::{AnyElement, Context, IntoElement, div, img, prelude::*, px, relative};

use super::head::dispatch;
use super::page::{SIDE, frame};
use super::{LibraryEvent, LibraryView};
use crate::kit::{Btn, btn, s};
use crate::theme::{Tokens, ty};
use crate::widgets::Mono as _;

/// What a button on the checklist asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    /// Look again.
    Again,
    /// The Engine page's Docker card.
    ShowHow,
    /// The machine's one-password setup.
    SetUp,
    /// Settings › Machine, with doctor's own words.
    Details,
}

impl From<MacOffer> for Act {
    fn from(o: MacOffer) -> Act {
        match o {
            MacOffer::Again => Act::Again,
            MacOffer::ShowHow => Act::ShowHow,
            MacOffer::SetUp => Act::SetUp,
            MacOffer::Details => Act::Details,
        }
    }
}

fn nowrap(d: gpui::Div) -> gpui::Div {
    d.min_w_0()
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
}

fn terminal(t: &Tokens, lines: &[(String, String)]) -> gpui::Div {
    let mut box_ = frame(t)
        .bg(t.well)
        .px(px(20.))
        .py(px(16.))
        .gap(px(4.))
        .mono_face()
        .text_size(px(ty::BASE));
    for (cmd, note) in lines {
        box_ = box_.child(
            nowrap(div())
                .flex()
                .gap(px(8.))
                .child(div().flex_none().text_color(t.dim).child("$"))
                .child(div().flex_none().text_color(t.bright).child(s(cmd)))
                .child(
                    nowrap(div())
                        .text_color(t.dim)
                        .child(s(&format!("# {note}"))),
                ),
        );
    }
    box_
}

fn way(t: &Tokens, i: usize, w: &WayCard, cx: &mut Context<LibraryView>) -> AnyElement {
    let lead = i == 0;
    let el = frame(t)
        .id(("way", i))
        .flex_1()
        .min_w_0()
        .gap(px(8.))
        .p(px(18.))
        .when(lead, |d| d.border_color(t.line2))
        .cursor_pointer()
        .hover(|d| d.border_color(t.dim))
        .child(
            nowrap(div())
                .font_weight(ty::SEMIBOLD)
                .text_color(if lead { t.accent } else { t.bright })
                .child(w.title),
        )
        .child(
            div()
                .line_height(px(ty::LH_19))
                .text_color(t.text)
                .child(s(&w.detail)),
        )
        .child(div().flex_1())
        .child(
            nowrap(div())
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .child(s(&w.key)),
        );
    let el = match w.way {
        Way::OpenFolder => el.on_click(dispatch(&crate::actions::OpenFolder)),
        Way::NewStack => el.on_click(dispatch(&crate::actions::NewStack)),
        Way::RunContainer => match w.copies.clone() {
            Some(cmd) => el.on_click(cx.listener(move |this, _, _, cx| {
                crate::outward::copy(cx, &cmd);
                this.say(doze_containers_view::home::COPIED_COMMAND, cx);
            })),
            None => el
                .on_click(cx.listener(|_, _, _, cx| cx.emit(LibraryEvent::FirstRun(Act::ShowHow)))),
        },
    };
    el.into_any_element()
}

fn ways(t: &Tokens, v: &LibraryView, cx: &mut Context<LibraryView>) -> gpui::Div {
    div().flex().items_stretch().gap(px(12.)).children(
        v.pulse
            .ways
            .iter()
            .enumerate()
            .map(|(i, w)| way(t, i, w, cx)),
    )
}

fn drop_zone(t: &Tokens) -> gpui::Div {
    div()
        .p(px(16.))
        .rounded(px(12.))
        .border_1()
        .border_dashed()
        .border_color(t.line2)
        .flex()
        .justify_center()
        .text_color(t.dim)
        .child(words::DROP)
}

fn step_mark(t: &Tokens, m: Mark) -> gpui::Div {
    let (glyph, c) = match m {
        Mark::Done => ("✓", t.good),
        Mark::Working => ("…", t.cool),
        Mark::Ahead => ("○", t.accent),
        Mark::Note => ("–", t.dim),
    };
    div()
        .w(px(18.))
        .flex_none()
        .font_weight(ty::SEMIBOLD)
        .text_color(c)
        .child(glyph)
}

/// One step: its mark, what it is, in plain words, and what it offers (the primary only where it changes something).
fn step(t: &Tokens, i: usize, st: &MacStep, cx: &mut Context<LibraryView>) -> gpui::Div {
    let mut text = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(3.))
        .child(div().text_color(t.bright).child(st.title))
        .child(
            div()
                .line_height(px(ty::LH_18))
                .text_color(t.dim)
                .child(s(&st.detail)),
        );
    if !st.offers.is_empty() {
        let mut row = div().flex().gap(px(8.)).pt(px(6.));
        for (j, offer) in st.offers.iter().enumerate() {
            let act = Act::from(*offer);
            let kind = if offer.primary() {
                Btn::Primary
            } else {
                Btn::Plain
            };
            let e = cx.entity();
            row = row.child(btn(
                t,
                ("mac-offer", i * 4 + j),
                offer.label(),
                "",
                kind,
                Some(Box::new(move |_, _, cx| {
                    e.update(cx, |_, cx| cx.emit(LibraryEvent::FirstRun(act)))
                })),
            ));
        }
        text = text.child(row);
    }
    div()
        .flex()
        .items_start()
        .gap(px(10.))
        .child(step_mark(t, st.mark))
        .child(text)
}

fn this_mac(t: &Tokens, v: &LibraryView, cx: &mut Context<LibraryView>) -> gpui::Div {
    let m = &v.pulse.mac;
    #[allow(clippy::cast_precision_loss)] // WHY: a share of a bar's width
    let share = m.done as f32 / m.of.max(1) as f32;
    let mut card = frame(t).gap(px(14.)).p(px(20.)).child(
        div()
            .flex()
            .items_baseline()
            .justify_between()
            .child(
                div()
                    .text_size(px(ty::MD_UP))
                    .font_weight(ty::SEMIBOLD)
                    .text_color(t.bright)
                    .child("This Mac"),
            )
            .child(div().text_color(t.dim).child(s(&m.ready))),
    );
    // The bar only once a step is done: an empty bar on a fresh Mac reads as failure.
    if m.done > 0 {
        card = card.child(
            div()
                .h(px(4.))
                .rounded(px(2.))
                .bg(t.line)
                .overflow_hidden()
                .child(div().h_full().w(relative(share)).bg(t.good)),
        );
    }
    for (i, st) in m.steps.iter().enumerate() {
        card = card.child(step(t, i, st, cx));
    }
    card
}

/// The first run.
pub(super) fn first_run(
    t: &Tokens,
    v: &LibraryView,
    wide: bool,
    cx: &mut Context<LibraryView>,
) -> AnyElement {
    let left = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(28.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .child(img("brand/doze.svg").size(px(48.)).flex_none())
                .child(
                    div()
                        .max_w(px(640.))
                        .text_size(px(ty::HERO))
                        .line_height(px(ty::LH_40))
                        .font_weight(ty::SEMIBOLD)
                        .text_color(t.bright)
                        .child(words::PROMISE),
                )
                .child(
                    div()
                        .max_w(px(600.))
                        .text_size(px(ty::LG))
                        .line_height(px(ty::LH_24))
                        .text_color(t.dim)
                        .child(words::PROMISE_LINE),
                ),
        )
        .child(terminal(t, &v.pulse.example).max_w(px(640.)))
        .child(ways(t, v, cx))
        .child(drop_zone(t));
    let mut right = div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(this_mac(t, v, cx));
    if let Some(own) = words::own_line(v.fed.own) {
        right = right.child(div().px(px(4.)).text_color(t.dim).child(s(&own)));
    }
    let right = if wide {
        right.w(px(380.)).flex_none()
    } else {
        right
    };
    div()
        .id("home-first-run")
        .debug_selector(|| "home-first-run".into())
        .size_full()
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .when(!wide, |d| d.flex_col())
                .items_start()
                .gap(px(48.))
                .px(px(56.))
                .py(px(48.))
                .child(left)
                .child(right),
        )
        .into_any_element()
}

/// Containers and no stack: the stacks' place offers the ways in; Needs you and Recent beside it.
pub(super) fn no_stack(
    t: &Tokens,
    v: &LibraryView,
    wide: bool,
    cx: &mut Context<LibraryView>,
) -> impl IntoElement {
    let main = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(12.))
        .child(super::page::heading(t, "Stacks", "none yet"))
        .child(
            div()
                .text_color(t.text)
                .child("A stack is a folder with a doze.hcl: databases, queues and your apps, each asleep until used."),
        )
        .child(ways(t, v, cx))
        .child(drop_zone(t));
    let mut side = div().flex().flex_col().gap(px(20.)).min_w_0();
    if v.pulse.needs.is_empty() {
        side = side.child(super::needs::calm(t, &v.pulse.checks));
    }
    side = side.child(super::recent::list(t, &v.pulse.recent, v.pulse.recent_none));
    let side = if wide {
        side.w(px(380.)).flex_none()
    } else {
        side
    };
    div()
        .flex()
        .when(wide, |d| d.items_start())
        .when(!wide, |d| d.flex_col().items_stretch())
        .gap(px(28.))
        .px(px(SIDE))
        .pt(px(28.))
        .pb(px(40.))
        .child(main)
        .child(side)
}
