//! Recent: the last events across stacks (`doze_desk::pulse::Recent`): when, what, and why with the wake time.
//! There is no page of all activity, so there is no link to one.

use doze_desk::pulse::Recent;
use gpui::{IntoElement, div, prelude::*, px};

use super::page::{heading, ink};
use crate::kit::s;
use crate::theme::{Tokens, ty};
use crate::widgets::Mono as _;

pub(super) fn list(t: &Tokens, rows: &[Recent], none: &'static str) -> impl IntoElement {
    let mut col = div()
        .flex()
        .flex_col()
        .child(div().pb(px(8.)).child(heading(t, "Recent", "")));
    if rows.is_empty() {
        return col.child(
            div()
                .border_t_1()
                .border_color(t.line)
                .py(px(8.))
                .text_color(t.dim)
                .child(none),
        );
    }
    for r in rows {
        col = col.child(
            div()
                .flex()
                .items_baseline()
                .gap(px(10.))
                .py(px(7.))
                .border_t_1()
                .border_color(t.line)
                .whitespace_nowrap()
                .overflow_hidden()
                .child(
                    div()
                        .flex_none()
                        .w(px(46.))
                        .mono_face()
                        .text_size(px(ty::SM))
                        .text_color(t.dim)
                        .child(s(&r.at)),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(ink(t, r.tone))
                        .child(s(&r.what)),
                )
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_color(t.dim)
                        .child(s(&r.why)),
                ),
        );
    }
    col
}
