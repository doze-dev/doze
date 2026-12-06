//! Home's two sections, peers in one grammar: Stacks (from a doze.hcl) and Containers (run with docker or
//! compose). Each is the same table; the side nobody uses is one quiet line, never greyed out; the used side
//! comes first. With neither, two equal cards and no question asked.

use doze_desk::containers::{FIRST_COMMAND, Section};
use doze_desk::library::Library;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::LibraryView;
use crate::kit::{Btn, btn, chip_of, mono, s};
use crate::theme::{Tokens, ty};

/// What each section is, said beside its title.
const fn what(section: Section) -> (&'static str, &'static str) {
    match section {
        Section::Stacks => ("Stacks", "from a doze.hcl"),
        Section::Containers => ("Containers", "run with docker or compose"),
    }
}

/// What the stacks' side says while there are none: the containers' line, with the words swapped.
const STACKS_QUIET: &str = "none yet · databases and queues without containers";

fn dispatch(a: &dyn gpui::Action) -> crate::kit::Click {
    let a = a.boxed_clone();
    Box::new(move |_, window, cx| window.dispatch_action(a.boxed_clone(), cx))
}

fn title(t: &Tokens, section: Section) -> gpui::Div {
    let (name, sub) = what(section);
    div()
        .flex()
        .items_baseline()
        .gap(px(10.))
        .child(
            div()
                .text_size(px(ty::MD_UP))
                .font_weight(ty::HEADING)
                .text_color(t.bright)
                .child(name),
        )
        .child(div().text_size(px(ty::SM)).text_color(t.dim).child(sub))
}

/// The unused side: its title, one quiet line, and the one thing to do about it.
fn quiet(t: &Tokens, section: Section, lib: &Library, cx: &mut Context<LibraryView>) -> gpui::Div {
    let (name, _) = what(section);
    let (words, button) = match section {
        Section::Stacks => (
            STACKS_QUIET.to_owned(),
            btn(
                t,
                "quiet-open-folder",
                "Open a folder",
                "",
                Btn::Plain,
                Some(dispatch(&crate::actions::OpenFolder)),
            ),
        ),
        Section::Containers => {
            let e = cx.entity();
            (
                lib.containers_quiet.clone(),
                btn(
                    t,
                    "quiet-run-image",
                    "Run an image",
                    "",
                    Btn::Plain,
                    Some(Box::new(move |_, _, cx| {
                        e.update(cx, |this, cx| this.open_containers(cx));
                    })),
                ),
            )
        }
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.))
        .mx(px(28.))
        .child(
            div()
                .text_size(px(ty::MD_UP))
                .font_weight(ty::HEADING)
                .text_color(t.bright)
                .child(name),
        )
        .child(
            div()
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .child(s(&words)),
        )
        .child(button)
}

/// The sections in order: the used side first, each as its table, an unused side as its quiet line.
pub(super) fn sections(
    t: &Tokens,
    v: &LibraryView,
    cx: &mut Context<LibraryView>,
) -> Vec<AnyElement> {
    let order = match v.lib.first {
        Section::Stacks => [Section::Stacks, Section::Containers],
        Section::Containers => [Section::Containers, Section::Stacks],
    };
    let mut out = Vec::new();
    for (i, section) in order.into_iter().enumerate() {
        let empty = match section {
            Section::Stacks => v.lib.stacks.is_empty(),
            Section::Containers => v.lib.containers.is_empty(),
        };
        let gap = if i == 0 { 0. } else { 20. };
        if empty {
            out.push(
                div()
                    .mt(px(gap))
                    .child(quiet(t, section, &v.lib, cx))
                    .into_any_element(),
            );
        } else {
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(8.))
                    .mt(px(gap))
                    .child(title(t, section).mx(px(28.)))
                    .child(super::rows::table(t, v, section, cx))
                    .into_any_element(),
            );
        }
    }
    out
}

fn card(t: &Tokens, title: &'static str, sentence: String) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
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
                .child(title),
        )
        .child(
            div()
                .text_size(px(ty::SM_UP))
                .line_height(px(ty::LH_18))
                .text_color(t.text)
                .child(sentence),
        )
}

fn buttons(a: impl IntoElement, b: impl IntoElement) -> gpui::Div {
    div().flex().gap(px(8.)).mt(px(6.)).child(a).child(b)
}

fn stacks_card(t: &Tokens) -> gpui::Div {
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
    card(t, "Stacks", "Databases, queues, cloud APIs and your own apps, declared in one doze.hcl. They run as plain processes and sleep until used.".to_owned())
        .child(div().text_size(px(ty::SM)).text_color(t.dim).child("Drop a project folder here"))
        .child(buttons(open, new))
}

fn containers_card(t: &Tokens, lib: &Library, cx: &mut Context<LibraryView>) -> gpui::Div {
    let (copy, point) = (cx.entity(), cx.entity());
    let copy = btn(
        t,
        "copy-first-command",
        "Copy the command",
        "",
        Btn::Plain,
        Some(Box::new(move |_, _, cx| {
            crate::outward::copy(cx, FIRST_COMMAND);
            copy.update(cx, |this, cx| {
                this.say("copied the command to the clipboard", cx);
            });
        })),
    );
    let point = btn(
        t,
        "point-docker",
        "Point docker at Doze…",
        "",
        Btn::Plain,
        Some(Box::new(move |_, _, cx| {
            point.update(cx, |this, cx| this.open_containers(cx));
        })),
    );
    card(t, "Containers", lib.containers_day_one.clone())
        .child(mono(FIRST_COMMAND, ty::SM, t.dim))
        .child(buttons(copy, point))
}

/// Day one: two equal cards, no default side.
pub(super) fn day_one(
    t: &Tokens,
    lib: &Library,
    cx: &mut Context<LibraryView>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .gap(px(14.))
        .mx(px(28.))
        .mb(px(14.))
        .child(stacks_card(t))
        .child(containers_card(t, lib, cx))
}
