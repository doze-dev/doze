//! The tab's own pieces, in the app's components: the side list (Settings' list), a page's head, a card of facts
//! (the service page's `.card` and `.kv`), and a table's head and rows.

use doze_desk::page::parts::Kv;
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px};

use super::ContainersView;
use crate::instance::ui::{card, heading, kv_row};
use crate::kit::{flip_copied, s, says_copied};
use crate::theme::{Tokens, ty};
use crate::widgets::small_heading;

/// The side list: each page with its count.
pub(super) fn side(
    t: &Tokens,
    v: &ContainersView,
    cx: &mut Context<ContainersView>,
) -> impl IntoElement {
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
            "Containers",
            ty::XS,
            ty::SEMIBOLD,
            t.dim,
        )))
        .children(v.side.iter().map(|item| {
            let (pane, on) = (item.pane, item.pane == v.pane);
            div()
                .id(SharedString::from(format!("side-{}", item.title)))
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
                .on_click(cx.listener(move |v, _, _, cx| v.show(pane, cx)))
                .child(
                    div()
                        .flex_1()
                        .when(on, |d| d.font_weight(ty::SEMIBOLD))
                        .child(item.title),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(ty::XS_UP))
                        .text_color(if on { t.text } else { t.dim })
                        .font_features(ty::tabular())
                        .child(item.count.map(|n| n.to_string()).unwrap_or_default()),
                )
        }))
        .child(div().flex_1())
        .child(div().h(px(1.)).mx(px(8.)).mb(px(6.)).bg(t.line))
        .child(super::corner::corner(
            t,
            &v.vitals,
            v.state.is_last_word(),
            cx,
        ))
}

/// The height of the line beside a page's title.
const SUB_H: f32 = 20.;

/// A page's head: its title, a dim line beside it, and what goes at the right. Of the line, a part that has no room goes
/// whole: it wraps under the one line that is drawn.
pub(super) fn head(t: &Tokens, title: &str, sub: &str, right: Vec<AnyElement>) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .text_size(px(ty::XL))
                .font_weight(ty::HEADING)
                .text_color(t.bright)
                .flex_none()
                .child(s(title)),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .flex_wrap()
                .min_w_0()
                .h(px(SUB_H))
                .line_height(px(SUB_H))
                .overflow_hidden()
                .text_color(t.dim)
                .children(sub.split(" · ").enumerate().map(|(i, part)| {
                    let said = if i == 0 {
                        part.to_owned()
                    } else {
                        format!("\u{a0}· {part}")
                    };
                    div()
                        .max_w_full()
                        .h(px(SUB_H))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(s(&said))
                })),
        )
        .children(right)
}

/// A card titled `title` with its facts, each copyable when it is something to copy.
pub(super) fn facts(
    t: &Tokens,
    title: &str,
    rows: &[Kv],
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    facts_after(t, title, None, rows, cx)
}

/// [`facts`] with a sentence before them (the state card's).
pub(super) fn facts_after(
    t: &Tokens,
    title: &str,
    lead: Option<&str>,
    rows: &[Kv],
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let c = card(t)
        .child(heading(t, title, None))
        .children(lead.map(|l| {
            div()
                .text_size(px(ty::SM_UP))
                .line_height(px(ty::LH_18))
                .child(s(l))
        }));
    listed(t, c, title, rows, cx)
}

/// `rows` in the card `c` titled `title`, each with its Copy.
fn listed(
    t: &Tokens,
    mut c: gpui::Div,
    title: &str,
    rows: &[Kv],
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    for r in rows {
        let id = format!("ct-copy-{title}-{}", r.k);
        let copied = says_copied(&id, cx);
        let (text, weak) = (r.copy.clone(), cx.entity().downgrade());
        c = c.child(kv_row(t, r, copied, move |_, _, cx| {
            crate::outward::copy(cx, &text);
            let id = id.clone();
            let _ = weak.update(cx, |_, cx| flip_copied(id, cx));
        }));
    }
    c
}

/// A table's column: its heading in sentence case, its width (`None`: the rest of the row), the least it gives way
/// to in a narrow window, and whether it shows in a window narrower than `list::WIDE` (as the list's Created does
/// not).
pub(super) struct Col {
    pub(super) name: &'static str,
    pub(super) w: Option<f32>,
    pub(super) min: f32,
    pub(super) narrow: bool,
}

/// A table's head row: its columns' headings, those the window's width shows.
pub(super) fn table_head(t: &Tokens, cols: &[Col], wide: bool) -> gpui::Div {
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .px(px(16.))
        .pt(px(10.))
        .pb(px(8.));
    for c in cols.iter().filter(|c| wide || c.narrow) {
        row = row.child(width(div().min_w_0(), c).child(small_heading(
            c.name,
            ty::XS,
            ty::SEMIBOLD,
            t.dim,
        )));
    }
    row
}

/// A table row: a cell per column, in the head's widths and only where the head shows its column; a line above it.
pub(super) fn table_row(t: &Tokens, cols: &[Col], wide: bool, cells: Vec<AnyElement>) -> gpui::Div {
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(38.))
        .px(px(16.))
        .border_t_1()
        .border_color(t.line);
    for (cell, c) in cells.into_iter().zip(cols) {
        if wide || c.narrow {
            row = row.child(width(div().min_w_0().overflow_hidden(), c).child(cell));
        }
    }
    row
}

fn width(d: gpui::Div, c: &Col) -> gpui::Div {
    let d = match c.w {
        Some(w) => d.w(px(w)),
        None => d.flex_1(),
    };
    d.flex_shrink(1.).min_w(px(c.min))
}

/// A table: its head and rows in one panel.
pub(super) fn table(t: &Tokens, head: gpui::Div, rows: Vec<gpui::Div>) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .rounded(px(10.))
        .border_1()
        .border_color(t.line)
        .bg(t.panel)
        .child(head)
        .children(rows)
}
