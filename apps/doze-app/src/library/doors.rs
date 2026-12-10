//! Home's two doors and the bar under them (`doze_desk::containers::doors`): Stacks and Containers, each with what
//! it holds and what that costs, the open one a card ringed in its share's colour, the closed one the page's
//! ground. The bar splits everything doze holds between them in the same two colours. A click on a door, or its key
//! (⌘⇧S, ⌘⇧C), opens it.

use doze_desk::containers::doors::{Door, DoorSays};
use gpui::{Context, Hsla, IntoElement, SharedString, div, prelude::*, px, relative};

use super::{LibraryEvent, LibraryView};
use crate::kit::{chip_of, s};
use crate::theme::{Tokens, ty};
use crate::widgets::tip;

/// The page's side margin, as the head and the stacks' table have it.
const EDGE: f32 = 28.;

/// Each door's colour: the categorical ramp's first two (no status hue, so neither reads as awake or broken).
fn colour(t: &Tokens, d: Door) -> Hsla {
    match d {
        Door::Stacks => t.cat(0),
        Door::Containers => t.cat(1),
    }
}

fn figure(t: &Tokens, says: &DoorSays, on: bool) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_baseline()
        .gap(px(6.))
        .whitespace_nowrap()
        .when(!says.what.is_empty(), |d| {
            d.child(
                div()
                    .text_size(px(ty::SM))
                    .text_color(t.dim)
                    .child(s(&says.what)),
            )
        })
        .when(!says.figure.is_empty(), |d| {
            d.child(
                div()
                    .text_size(px(ty::LG))
                    .font_weight(ty::SEMIBOLD)
                    .font_features(ty::tabular())
                    .text_color(if on { t.bright } else { t.text })
                    .child(s(&says.figure)),
            )
        })
}

fn door(
    t: &Tokens,
    d: Door,
    (says, on): (&DoorSays, bool),
    cx: &mut Context<LibraryView>,
) -> impl IntoElement {
    let key = match d {
        Door::Stacks => "Stacks door",
        Door::Containers => "Containers door",
    };
    div()
        .id(SharedString::from(format!("door-{}", d.word())))
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(12.))
        .px(px(16.))
        .py(px(11.))
        .rounded(px(10.))
        // The open door is the page's card, ringed in its share's colour; the closed one is the page's ground,
        // inset by the ring's extra pixel so both are the same size.
        .when(on, |x| {
            x.border_2()
                .border_color(colour(t, d))
                .bg(t.panel)
                .shadow(t.lift())
        })
        .when(!on, |x| {
            x.m(px(1.))
                .border_1()
                .border_color(t.line)
                .cursor_pointer()
                .hover(|x| x.bg(t.panel))
        })
        .tooltip(tip(format!("{}  {}", says.title, chip_of(key))))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(LibraryEvent::Door(d))))
        .child(
            div()
                .size(px(10.))
                .flex_none()
                .rounded(px(3.))
                .bg(colour(t, d)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(ty::LG))
                        .font_weight(ty::HEADING)
                        .text_color(if on { t.bright } else { t.text })
                        .child(says.title),
                )
                .child(
                    div()
                        .text_size(px(ty::SM))
                        .text_color(t.dim)
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(s(&says.line)),
                ),
        )
        .child(figure(t, says, on))
}

/// The bar: the stacks' share, then the engine's; the page's well while nothing holds anything.
fn bar(t: &Tokens, share: Option<f32>) -> gpui::Div {
    let b = div()
        .flex()
        .h(px(6.))
        .rounded(px(3.))
        .overflow_hidden()
        .bg(t.well);
    match share {
        Some(share) => b
            .child(
                div()
                    .h_full()
                    .w(relative(share))
                    .bg(colour(t, Door::Stacks)),
            )
            .child(div().h_full().flex_1().bg(colour(t, Door::Containers))),
        None => b,
    }
}

/// The doors and the bar, under Home's head.
pub(super) fn doors(
    t: &Tokens,
    v: &LibraryView,
    cx: &mut Context<LibraryView>,
) -> impl IntoElement {
    let d = &v.doors;
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(10.))
        .mx(px(EDGE))
        .mb(px(16.))
        .child(
            div()
                .flex()
                .gap(px(12.))
                .child(door(
                    t,
                    Door::Stacks,
                    (&d.stacks, v.door == Door::Stacks),
                    cx,
                ))
                .child(door(
                    t,
                    Door::Containers,
                    (&d.containers, v.door == Door::Containers),
                    cx,
                )),
        )
        .child(bar(t, d.share))
}
