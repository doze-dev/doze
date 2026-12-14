//! The Grid with nothing to cross: in place of a table of blanks, the card every stack page uses (`.card`), sized to
//! what it says and set where the table would start. It says what the Grid shows, why it is empty in this stack, and
//! the lines of doze.hcl that would fill it; and it offers the List and the Map, which show these services now.

use doze_desk::overview::GridEmpty;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use crate::actions::EditConfig;
use crate::instance::ui::{card, code, text};
use crate::kit::{Btn, btn, chip_of};
use crate::overview::{OverviewView, View};
use crate::theme::{Tokens, ty};

/// As wide as reads well; narrower when the window is.
const MAX_W: f32 = 600.;

/// The card.
pub(super) fn card_of(t: &Tokens, e: &GridEmpty, cx: &mut Context<OverviewView>) -> AnyElement {
    let lines = e.example.lines().map(|l| {
        let note = l.trim_start().starts_with('#');
        div()
            .min_h(px(ty::LH_19))
            .whitespace_nowrap()
            .text_color(if note { t.dim } else { t.text })
            .child(text(l))
    });
    let mut ways = div().flex().flex_wrap().gap(px(8.)).pt(px(4.)).child(btn(
        t,
        "grid-empty-edit",
        "Edit doze.hcl",
        &chip_of("Edit doze.hcl"),
        Btn::Plain,
        Some(Box::new(|_, window, cx| {
            window.dispatch_action(Box::new(EditConfig), cx)
        })),
    ));
    if e.others {
        for (id, label, key, view) in [
            ("grid-empty-list", "Show in List", "List", View::List),
            ("grid-empty-map", "Show in Map", "Map", View::Map),
        ] {
            ways = ways.child(btn(
                t,
                id,
                label,
                &chip_of(key),
                Btn::Plain,
                Some(Box::new(
                    cx.listener(move |v, _, _, cx| v.set_view(view, cx)),
                )),
            ));
        }
    }
    div()
        .flex_none()
        .mx(px(28.))
        .mb(px(14.))
        .child(
            card(t)
                .id("grid-empty")
                .max_w(px(MAX_W))
                .gap(px(10.))
                .px(px(20.))
                .py(px(18.))
                .child(
                    div()
                        .text_size(px(ty::MD_UP))
                        .font_weight(ty::SEMIBOLD)
                        .text_color(t.bright)
                        .child(text(&e.title)),
                )
                .child(div().text_color(t.text).child(text(&e.why)))
                .child(div().text_color(t.dim).child(text(&e.how)))
                .child(code(t).overflow_hidden().children(lines))
                .child(ways),
        )
        .into_any_element()
}
