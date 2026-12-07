//! The first-run checklist's card at the top of Home (`doze_desk::containers::first_run`), inside Home's scroll so
//! the page under it scrolls on as one: nothing below it is cut away. The window keeps the steps and does what a
//! button asks (`shell::first_run`).

use doze_desk::containers::first_run::{self, Offer, State, Step};
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::{LibraryEvent, LibraryView};
use crate::kit::s;
use crate::theme::{Tokens, ty};

/// What a button on the card asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    /// Look again.
    Again,
    /// The Engine page's Docker card.
    ShowHow,
    /// Hide the card for good.
    Away,
}

fn mark(t: &Tokens, state: State) -> AnyElement {
    let (glyph, c) = match state {
        State::Done => ("✓", t.good),
        State::Working => ("…", t.cool),
        State::Failed => ("!", t.warn),
        State::NotBuilt => ("–", t.dim),
    };
    div()
        .w(px(18.))
        .flex_none()
        .text_color(c)
        .font_weight(ty::SEMIBOLD)
        .child(glyph)
        .into_any_element()
}

fn link(t: &Tokens, label: &str) -> gpui::Div {
    div()
        .flex_none()
        .px(px(10.))
        .py(px(3.))
        .rounded(px(6.))
        .border_1()
        .border_color(t.line2)
        .text_size(px(ty::SM))
        .text_color(t.text)
        .cursor_pointer()
        .child(s(label))
}

fn button(
    t: &Tokens,
    id: (&'static str, usize),
    label: &str,
    act: Act,
    cx: &mut Context<LibraryView>,
) -> AnyElement {
    let hover = t.dim;
    let bright = t.bright;
    link(t, label)
        .id(id)
        .hover(move |x| x.border_color(hover).text_color(bright))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(LibraryEvent::FirstRun(act))))
        .into_any_element()
}

fn row(t: &Tokens, i: usize, st: &Step, cx: &mut Context<LibraryView>) -> AnyElement {
    let dim = st.state == State::NotBuilt;
    let detail_c = if st.state == State::Failed {
        t.warn
    } else {
        t.dim
    };
    let mut r = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .min_h(px(24.))
        .child(mark(t, st.state))
        .child(
            div()
                .w(px(260.))
                .flex_none()
                .text_color(if dim { t.dim } else { t.text })
                .child(st.title),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_color(detail_c)
                .child(s(&st.detail)),
        );
    if let Some(offer) = st.offer {
        let act = match offer {
            Offer::TryAgain => Act::Again,
            Offer::ShowHow => Act::ShowHow,
        };
        r = r.child(button(t, ("first-offer", i), offer.label(), act, cx));
    }
    r.into_any_element()
}

/// The card.
pub(super) fn card(t: &Tokens, steps: &[Step], cx: &mut Context<LibraryView>) -> AnyElement {
    let done = first_run::finished(steps);
    let head = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .text_size(px(ty::MD_UP))
                .font_weight(ty::HEADING)
                .text_color(t.bright)
                .child("Getting Doze ready"),
        )
        .child(div().flex_1().text_color(t.dim).child(if done {
            "Everything Doze can do here is done."
        } else {
            "Doze is open meanwhile: nothing here blocks it."
        }))
        .child(button(t, ("first-away", 0), "Put away", Act::Away, cx));
    div()
        .flex_none()
        .mx(px(28.))
        .mt(px(14.))
        .mb(px(6.))
        .px(px(16.))
        .py(px(12.))
        .rounded(px(10.))
        .border_1()
        .border_color(t.line2)
        .bg(t.panel)
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(head)
        .children(
            steps
                .iter()
                .enumerate()
                .map(|(i, st)| row(t, i, st, cx))
                .collect::<Vec<_>>(),
        )
        .into_any_element()
}
