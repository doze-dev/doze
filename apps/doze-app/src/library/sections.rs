//! What the Stacks door holds: the stacks' table, or, with no stack yet, the card that says what a stack is and how
//! to add one. The containers are the Containers door's (Home's other door), not listed here again.

use doze_desk::containers::Section;
use gpui::{Context, IntoElement, div, prelude::*, px};

use super::LibraryView;
use crate::kit::{Btn, btn, chip_of};
use crate::theme::{Tokens, ty};

fn dispatch(a: &dyn gpui::Action) -> crate::kit::Click {
    let a = a.boxed_clone();
    Box::new(move |_, window, cx| window.dispatch_action(a.boxed_clone(), cx))
}

/// The stacks, as today's table.
pub(super) fn stacks(
    t: &Tokens,
    v: &LibraryView,
    cx: &mut Context<LibraryView>,
) -> impl IntoElement {
    super::rows::table(t, v, Section::Stacks, cx)
}

/// No stack yet: what a stack is, and the two ways to make one. Containers run without a stack: the line under
/// the card says where they are when there are some.
pub(super) fn day_one(
    t: &Tokens,
    containers: usize,
    cx: &mut Context<LibraryView>,
) -> impl IntoElement {
    let open = btn(
        t,
        "drop-open",
        "Open folder…",
        &chip_of("Open folder…"),
        Btn::Plain,
        Some(dispatch(&crate::actions::OpenFolder)),
    );
    let new = btn(
        t,
        "new-stack",
        "New stack…",
        &chip_of("New stack…"),
        Btn::Plain,
        Some(dispatch(&crate::actions::NewStack)),
    );
    let e = cx.entity();
    let elsewhere = (containers > 0).then(|| {
        div()
            .id("day-one-containers")
            .text_size(px(ty::SM))
            .text_color(t.cool)
            .cursor_pointer()
            .child(format!(
                "{containers} container{} run without a stack: they are behind the Containers door",
                if containers == 1 { "" } else { "s" }
            ))
            .on_click(move |_, _, cx| e.update(cx, |this, cx| this.open_containers(cx)))
    });
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(12.))
        .mx(px(28.))
        .mb(px(14.))
        .child(
            div()
                .flex()
                .flex_col()
                .max_w(px(560.))
                .gap(px(10.))
                .p(px(24.))
                .rounded(px(10.))
                .border_1()
                .border_color(t.line)
                .bg(t.panel)
                .child(
                    div()
                        .text_size(px(ty::MD_UP))
                        .font_weight(ty::HEADING)
                        .text_color(t.bright)
                        .child("No stack yet"),
                )
                .child(
                    div()
                        .text_size(px(ty::SM_UP))
                        .line_height(px(ty::LH_18))
                        .text_color(t.text)
                        .child("Databases, queues, cloud APIs and your own apps, declared in one doze.hcl. They run as plain processes and sleep until used."),
                )
                .child(div().text_size(px(ty::SM)).text_color(t.dim).child("Drop a project folder here"))
                .child(div().flex().gap(px(8.)).mt(px(6.)).child(open).child(new)),
        )
        .children(elsewhere)
}
