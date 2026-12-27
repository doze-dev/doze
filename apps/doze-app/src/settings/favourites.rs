//! Settings › General's Favourites: what the menu bar lists on top, each with a way to take it away; the ones whose
//! stack or service is gone, which the menu bar leaves out; and the sixth, waiting for a place.

use doze_desk::StackView;
use doze_desk::favourites::{Favourite, Place, place};
use gpui::{AnyElement, App, IntoElement, div, prelude::*, px};

use super::general::set_row;
use crate::favourites;
use crate::instance::ui::text;
use crate::kit::{Btn, btn};
use crate::theme::{Tokens, ty};
use crate::widgets::{icon, tip};

pub(super) fn row(t: &Tokens, stacks: &[StackView], cx: &App) -> impl IntoElement + use<> {
    let kept = favourites::list(cx);
    let waiting = favourites::waiting(cx);
    let list = if kept.is_empty() {
        div()
            .pt(px(4.))
            .text_color(t.dim)
            .child(text(
                "None yet. Press the star beside a stack's name, or beside a service that has a page.",
            ))
            .into_any_element()
    } else {
        div()
            .flex()
            .flex_col()
            .rounded(px(10.))
            .border_1()
            .border_color(t.line)
            .bg(t.panel)
            .overflow_hidden()
            .children(kept.iter().enumerate().map(|(i, f)| line(t, i, f, stacks)))
            .into_any_element()
    };
    let body = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .children(waiting.map(|f| wait(t, &f.name(stacks))))
        .child(list);
    set_row(
        t,
        "Favourites",
        concat!(
            "at the top of the ",
            doze_desk::menu_bar!(),
            "'s menu, five at most"
        ),
        body,
    )
    .pb(px(22.))
}

/// The sixth, over the five.
fn wait(t: &Tokens, name: &str) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(t.bright)
                .child(text(&favourites::full_words(name))),
        )
        .child(btn(
            t,
            "favourite-leave",
            "Keep these five",
            "",
            Btn::Quiet,
            Some(Box::new(|_, _, cx| favourites::forget_waiting(cx))),
        ))
        .into_any_element()
}

/// One of them: the star, its name, what pressing it in the menu bar does, and ✕.
fn line(t: &Tokens, i: usize, f: &Favourite, stacks: &[StackView]) -> AnyElement {
    let (gone, what) = match place(f, stacks) {
        Place::Gone(why) => (
            true,
            format!(
                concat!("{}, so the ", doze_desk::menu_bar!(), " leaves it out"),
                why
            ),
        ),
        Place::Stack(_) => (false, "the stack's menu".to_owned()),
        Place::Page { .. } => (false, "opens its page".to_owned()),
        Place::Shut(_) => (false, "opens its page while it is up".to_owned()),
    };
    let (name, sel, away) = (f.name(stacks), t.sel, f.clone());
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .pl(px(12.))
        .pr(px(6.))
        .py(px(5.))
        .when(i > 0, |d| d.border_t_1().border_color(t.line))
        .child(icon(
            "icons/star-on.svg",
            14.,
            if gone { t.dim } else { t.accent },
        ))
        .child(
            div()
                .w(px(220.))
                .flex_none()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .font_weight(ty::SEMIBOLD)
                .text_color(if gone { t.dim } else { t.bright })
                .child(text(&name)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_color(if gone { t.warn } else { t.dim })
                .child(text(&what)),
        )
        .child(
            div()
                .id(("favourite-remove", i))
                .size(px(28.))
                .flex_none()
                .rounded(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |d| d.bg(sel))
                .child(icon("icons/close.svg", 14., t.dim))
                .tooltip(tip(format!("Remove {name} from favourites")))
                .on_click(move |_, _, cx| favourites::remove(&away, cx))
                .debug_selector(move || format!("favourite-remove-{i}")),
        )
        .into_any_element()
}
