//! The engine's corner at the foot of the side list (`doze_desk::containers::vitals`): its state and clock, the
//! VM's memory and its containers' CPU with the last two minutes under each, the disk, and a pull in
//! flight. A click opens the Engine page. Drawn from what the hub folded; it reads nothing itself.

use std::rc::Rc;

use doze_desk::containers::Pane;
use doze_desk::containers::vitals::{Meter, Vitals};
use gpui::{Context, Hsla, IntoElement, div, prelude::*, px};

use super::ContainersView;
use crate::instance::ui::KEY_W;
use crate::kit::{dot_tone, s};
use crate::theme::{Tokens, ty};
use crate::widgets::small_heading;

/// The height of a chart under its figure.
const CHART_H: f32 = 22.;

fn mark(t: &Tokens, dot: &str) -> gpui::Div {
    div()
        .size(px(6.))
        .flex_none()
        .rounded_full()
        .bg(dot_tone(t, dot))
}

/// A line that stays one line: cut with an ellipsis rather than wrapped.
fn line(d: gpui::Div) -> gpui::Div {
    d.min_w_0()
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
}

/// One figure: its name and value on one line, in the key and value columns of the app's `.kv` rows, and its chart
/// under it when it has one.
fn meter(t: &Tokens, m: &Meter, color: Hsla) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(12.))
                .child(
                    line(div().w(px(KEY_W)).flex_none())
                        .text_color(t.dim)
                        .child(m.k),
                )
                .child(
                    line(div().flex_1())
                        .text_color(t.bright)
                        .font_features(ty::tabular())
                        .child(s(&m.v)),
                ),
        )
        .when(m.points.len() > 1, |d| {
            d.child(
                div()
                    .relative()
                    .h(px(CHART_H))
                    .w_full()
                    .child(crate::instance::spark(
                        Rc::new(m.points.clone()),
                        m.lo,
                        m.hi.max(m.lo + 1.0),
                        color,
                    )),
            )
        })
}

/// The corner.
pub(super) fn corner(
    t: &Tokens,
    v: &Vitals,
    last_word: bool,
    cx: &mut Context<ContainersView>,
) -> impl IntoElement {
    // Its state's mark stays: that one is of now.
    let live = *t;
    let t = &if last_word { t.muted() } else { live };
    div()
        .id("engine-corner")
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(8.))
        // Its words start where the side list's do, and its hover fills what a row's does.
        .px(px(8.))
        .pt(px(10.))
        .pb(px(8.))
        .rounded(px(8.))
        .text_size(px(ty::XS_UP))
        .cursor_pointer()
        .hover(|d| d.bg(t.sel))
        .on_click(cx.listener(|v, _, _, cx| v.show(Pane::Engine, cx)))
        .child(small_heading("Engine", ty::XS, ty::SEMIBOLD, t.dim))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_color(t.bright)
                        .child(mark(t, v.dot))
                        .child(line(div()).child(s(&v.state))),
                )
                .when(!v.note.is_empty(), |d| {
                    d.child(line(div().pl(px(12.))).text_color(t.dim).child(s(&v.note)))
                }),
        )
        .children(v.pull.as_ref().map(|(dot, line)| {
            div()
                .flex()
                .items_start()
                .gap(px(6.))
                .child(div().pt(px(5.)).child(mark(t, dot)))
                .child(div().min_w_0().text_color(t.text).child(s(line)))
        }))
        .children(
            v.meters
                .iter()
                .enumerate()
                .map(|(i, m)| meter(t, m, t.cat(i))),
        )
}
