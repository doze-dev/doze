//! The mark of a container several stacks share, the same wherever it shows: two rings that overlap, in violet, alone
//! or in the "shared" pill. It stands where a switch would: no one stack turns such a container on or off.

use doze_display::SHARED_MARK;
use gpui::{Hsla, IntoElement, SharedString, div, prelude::*, px};

use crate::theme::{Tokens, mix, ty};
use crate::widgets::{icon, tip};

/// Its colour: the ramp's violet, which no state has.
pub(crate) fn ink(t: &Tokens) -> Hsla {
    t.cat(1)
}

/// The border of a tile, a card or a group that is shared.
pub(crate) fn border(t: &Tokens) -> Hsla {
    mix(ink(t), t.line, 28.)
}

/// The pill's border.
pub(crate) fn pill_border(t: &Tokens) -> Hsla {
    mix(ink(t), t.panel, 38.)
}

/// The two rings alone, `size` px.
pub(crate) fn rings(t: &Tokens, size: f32) -> impl IntoElement + use<> {
    icon("icons/shared.svg", size, ink(t))
}

/// The pill of the instance `name`: "shared as postgres-18" for the shared container `which`, or "shared" alone (`which`
/// empty) where that stands beside it; and why there is no switch.
pub(crate) fn pill(t: &Tokens, name: &str, which: &str) -> gpui::Stateful<gpui::Div> {
    let says = match doze_desk::shared::name_of(which).unwrap_or(which) {
        "" => SHARED_MARK.to_owned(),
        which => format!("{SHARED_MARK} as {which}"),
    };
    div()
        .id(SharedString::from(format!("shared-{name}")))
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(5.))
        .h(px(20.))
        .px(px(8.))
        .rounded(px(10.))
        .border_1()
        .border_color(pill_border(t))
        .text_size(px(ty::XS))
        .text_color(ink(t))
        .whitespace_nowrap()
        .child(rings(t, 12.))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .child(says),
        )
        .tooltip(tip(doze_desk::overview::titles::SHARED))
}
