//! Home's stacks as cards (`doze_desk::pulse::Card`): the name and what it is made of, a cell per service in its
//! state, the state in words, memory and connections, the last event and the uptime. The whole card opens the
//! stack; ↑ ↓ choose one and ⏎ opens it. Under them, what other doze programs run here, as one quiet line.

use doze_desk::library::Other;
use doze_desk::pulse::{Card, Cell};
use gpui::{Context, Hsla, IntoElement, div, prelude::*, px};

use super::LibraryView;
use super::page::{frame, heading};
use crate::kit::{s, tone};
use crate::theme::{Tokens, mix, ty};

fn nowrap(d: gpui::Div) -> gpui::Div {
    d.min_w_0()
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
}

fn cell_ink(t: &Tokens, c: Cell) -> Hsla {
    match c {
        Cell::Awake => t.good,
        Cell::Dozing => t.warn,
        Cell::Waking => t.cool,
        Cell::Failed => t.bad,
        Cell::Asleep => t.line2,
        // Visible against the card in both modes: a stopped stack's cells say how many it has.
        Cell::Off | Cell::Stopped => mix(t.dim, t.panel, 30.),
    }
}

fn cells(t: &Tokens, cs: &[Cell]) -> gpui::Div {
    div().flex().gap(px(2.)).h(px(8.)).children(
        cs.iter()
            .map(|c| div().flex_1().h_full().rounded(px(2.)).bg(cell_ink(t, *c))),
    )
}

/// A right-aligned column: a figure over a dim line.
/// A right-hand column at least `w` wide, growing to its words: the card's last event is never cut.
fn right(t: &Tokens, (a, b): (&str, &str), w: f32, figure: bool) -> gpui::Div {
    let top = nowrap(div());
    let top = if figure {
        top.font_features(ty::tabular()).text_color(t.bright)
    } else {
        top.text_color(t.text)
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .min_w(px(w))
        .items_end()
        .gap(px(3.))
        .child(top.child(s(a)))
        .child(
            nowrap(div())
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .child(s(b)),
        )
}

/// The name, and what it is made of.
fn name(t: &Tokens, c: &Card) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        // Wide enough for `2 modules · 4 apps · 2 containers · 2 shared`; it gives way before the cells do.
        .w(px(250.))
        .min_w(px(190.))
        .flex_shrink(1.)
        .gap(px(3.))
        .child(
            nowrap(div())
                .text_size(px(ty::MD_UP))
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bright)
                .child(s(&c.name)),
        )
        .child(
            nowrap(div())
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .child(s(&c.made)),
        )
}

fn card(
    t: &Tokens,
    i: usize,
    c: &Card,
    selected: bool,
    cx: &mut Context<LibraryView>,
) -> impl IntoElement {
    // Its figures are the last word of a daemon that does not answer: the state line alone says what is wrong, in its tone.
    let said = if c.last_word { t.muted() } else { *t };
    let id = format!("card-{i}");
    let over = crate::motion::hovered(&id);
    let (border, moving) = crate::motion::colour(
        &format!("{id}/border"),
        if selected {
            t.dim
        } else if over {
            t.line2
        } else {
            t.line
        },
    );
    let state = nowrap(div()).flex().children(c.state.iter().map(|b| {
        div()
            .flex_none()
            .text_color(if b.tone.is_empty() {
                t.text
            } else {
                tone(t, b.tone)
            })
            .child(s(&b.text))
    }));
    let key = c.key.clone();
    let el = frame(t)
        .id(gpui::SharedString::from(id.clone()))
        .flex_row()
        .items_center()
        .gap(px(20.))
        .px(px(20.))
        .py(px(16.))
        .border_color(border)
        .cursor_pointer()
        .when(selected, |d| d.shadow_md())
        .child(crate::motion::tick(moving))
        .child(name(t, c))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(96.))
                .gap(px(8.))
                // With none to show its words are in the middle, as the card's other columns are.
                .children((!c.cells.is_empty()).then(|| cells(&said, &c.cells)))
                .child(state),
        )
        .child(right(&said, (&c.mem, &c.sub), 120., !c.last_word))
        .child(right(&said, (&c.last, &c.up), 170., false))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.select(&key, cx);
            this.open(&key, cx);
        }));
    crate::motion::track(el, &id)
}

/// `Also on this machine:` and each other doze program's service, as chips.
fn others(t: &Tokens, others: &[Other]) -> impl IntoElement {
    nowrap(div())
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(4.))
        .py(px(6.))
        .text_color(t.dim)
        .child(div().flex_none().child("Also on this machine:"))
        .children(others.iter().enumerate().map(|(i, o)| {
            let url = o.url.clone();
            div()
                .id(("other", i))
                .flex_none()
                .px(px(8.))
                .py(px(3.))
                .rounded(px(6.))
                .border_1()
                .border_color(t.line)
                .child(s(&format!("{} · {}", o.name, o.owner)))
                .when(!url.is_empty(), |d| {
                    d.cursor_pointer()
                        .hover(|d| d.text_color(t.bright))
                        .on_click(move |_, _, cx| crate::outward::open_url(cx, &url))
                })
        }))
}

/// The stacks: the heading, a card each, the quiet line of what else runs.
pub(super) fn section(
    t: &Tokens,
    v: &LibraryView,
    cx: &mut Context<LibraryView>,
) -> impl IntoElement {
    let note = if v.pulse.cards.is_empty() {
        "Open a folder (⌘O) or make one (⌘N)"
    } else {
        "Open one to start, stop or sleep it"
    };
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(heading(t, "Stacks", note));
    for (i, c) in v.pulse.cards.iter().enumerate() {
        let sel = v.selected.as_deref() == Some(c.key.as_str());
        col = col.child(card(t, i, c, sel, cx));
    }
    if !v.lib.others.is_empty() {
        col = col.child(others(t, &v.lib.others));
    }
    col
}
