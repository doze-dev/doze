//! Settings' list at the left (Go `.sets .side`): General, Machine (how many parts are to do), About (the version);
//! doze's version at the foot.

use doze_desk::settings::machine::{side_word, to_do};
use gpui::{Context, IntoElement, div, prelude::*, px};

use super::{Section, SettingsView};
use crate::instance::ui::text;
use crate::theme::{Tokens, ty};
use crate::widgets::small_heading;

pub(super) fn side(
    t: &Tokens,
    v: &SettingsView,
    cx: &mut Context<SettingsView>,
) -> impl IntoElement {
    let machine = if v.parts.is_empty() {
        "checking…".to_owned()
    } else {
        side_word(&v.parts, v.left.as_ref().map_or(0, Vec::len))
    };
    let warn = to_do(&v.parts) > 0 || v.left.as_ref().is_some_and(|l| !l.is_empty());
    let on = |s: Section| v.section == s;
    div()
        .w(px(crate::widgets::SIDE_W))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(2.))
        .px(px(8.))
        .py(px(10.))
        .bg(t.side)
        .border_r_1()
        .border_color(t.line)
        .child(div().mx(px(8.)).mt(px(6.)).mb(px(8.)).child(small_heading(
            "Settings",
            ty::XS,
            ty::SEMIBOLD,
            t.dim,
        )))
        .child(item(
            t,
            on(Section::General),
            (Section::General, String::new(), false),
            cx,
        ))
        .child(item(
            t,
            on(Section::Machine),
            (Section::Machine, machine, warn),
            cx,
        ))
        .child(item(
            t,
            on(Section::About),
            (Section::About, crate::version().to_owned(), false),
            cx,
        ))
        .child(div().flex_1())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .p(px(8.))
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .child(text(&format!("doze {}", crate::version()))),
        )
}

/// One part in the list: its name, and its small word at the right.
fn item(
    t: &Tokens,
    on: bool,
    (s, small, warn): (Section, String, bool),
    cx: &mut Context<SettingsView>,
) -> impl IntoElement {
    let small_color = if warn {
        t.warn
    } else if on {
        t.text
    } else {
        t.dim
    };
    div()
        .id(s.title())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .h(px(30.))
        .px(px(8.))
        .rounded(px(7.))
        .whitespace_nowrap()
        .cursor_pointer()
        .text_color(if on { t.bright } else { t.text })
        .when(on, |d| d.bg(t.sel))
        .hover(|d| d.bg(t.sel))
        .on_click(cx.listener(move |v: &mut SettingsView, _, _, cx| v.show(s, false, cx)))
        .child(
            div()
                .flex_1()
                .when(on, |d| d.font_weight(ty::SEMIBOLD))
                .child(s.title()),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(ty::XS_UP))
                .text_color(small_color)
                .child(text(&small)),
        )
}
