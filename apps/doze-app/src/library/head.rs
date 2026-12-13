//! Home's head: the mark, the live sentence and the line under it (`doze_desk::pulse::Head`), Open folder… and New
//! stack…. Settings is ⌘, and ⌘K, not a button here.

use gpui::{Context, IntoElement, div, img, prelude::*, px};

use super::LibraryView;
use super::page::SIDE;
use crate::kit::{Btn, btn, chip_of, s};
use crate::theme::{Tokens, ty};
use crate::widgets::tip;
use doze_desk::titles;

/// A click that does what the action table's row does (Open folder ⌘O, New stack ⌘N).
pub(super) fn dispatch(a: &dyn gpui::Action) -> crate::kit::Click {
    let a = a.boxed_clone();
    Box::new(move |_, window, cx| window.dispatch_action(a.boxed_clone(), cx))
}

pub(super) fn head(
    t: &Tokens,
    v: &LibraryView,
    _cx: &mut Context<LibraryView>,
) -> impl IntoElement {
    let h = &v.pulse.head;
    let words = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .flex_1()
        .min_w_0()
        // Prose, so it may take a second line at the narrowest window rather than lose its end.
        .child(
            div()
                .text_size(px(ty::FIGURE))
                .line_height(px(ty::LH_30))
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bright)
                .child(s(&h.title)),
        )
        .child(
            div()
                .text_color(t.dim)
                .line_height(px(ty::LH_19))
                .child(s(&h.line)),
        );
    div()
        .debug_selector(|| "home-head".into())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(16.))
        .px(px(SIDE))
        .pt(px(28.))
        .child(img("brand/doze.svg").size(px(36.)).flex_none())
        .child(words)
        .child(
            btn(
                t,
                "open-folder",
                "Open folder…",
                &chip_of("Open folder…"),
                Btn::Plain,
                Some(dispatch(&crate::actions::OpenFolder)),
            )
            .tooltip(tip(titles::OPEN_FOLDER)),
        )
        .child(btn(
            t,
            "new-stack",
            "New stack…",
            &chip_of("New stack…"),
            Btn::Plain,
            Some(dispatch(&crate::actions::NewStack)),
        ))
}
