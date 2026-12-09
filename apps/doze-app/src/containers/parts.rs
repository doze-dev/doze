//! The tab's own pieces, in the app's components: the side list (Settings' list), a page's head, a card of facts
//! (the service page's `.card` and `.kv`), and a table's head and rows.

use doze_desk::page::parts::Kv;
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px};

use super::ContainersView;
use crate::instance::ui::{card, heading, kv_row};
use crate::kit::{flip_copied, s, says_copied};
use crate::theme::{Tokens, ty};
use crate::widgets::tracked;

/// The side list: each page with its count.
pub(super) fn side(
    t: &Tokens,
    v: &ContainersView,
    cx: &mut Context<ContainersView>,
) -> impl IntoElement {
    div()
        .w(px(190.))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(2.))
        .px(px(8.))
        .py(px(10.))
        .bg(t.side)
        .border_r_1()
        .border_color(t.line)
        .child(div().mx(px(8.)).mt(px(6.)).mb(px(8.)).child(tracked(
            "CONTAINERS",
            ty::XS,
            ty::SEMIBOLD,
            t.dim,
            0.88,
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
        .child(super::corner::corner(t, &v.vitals, cx))
}

/// A page's head: its title, a dim line beside it, and what goes at the right.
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
                .child(s(title)),
        )
        .child(div().min_w_0().text_color(t.dim).child(s(sub)))
        .child(div().flex_1())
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
    let mut c = card(t)
        .child(heading(t, title, None))
        .children(lead.map(|l| {
            div()
                .text_size(px(ty::SM_UP))
                .line_height(px(ty::LH_18))
                .child(s(l))
        }));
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

/// A table's head row: tracked capitals in fixed widths (`None`: the rest of the row).
pub(super) fn table_head(t: &Tokens, cols: &[(&str, Option<f32>)]) -> gpui::Div {
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .px(px(16.))
        .pt(px(10.))
        .pb(px(8.));
    for (name, w) in cols {
        row = row.child(width(div(), *w).child(tracked(
            &name.to_uppercase(),
            ty::XS,
            ty::SEMIBOLD,
            t.dim,
            0.88,
        )));
    }
    row
}

/// A table row: cells in the head's widths, a line above it.
pub(super) fn table_row(t: &Tokens, cells: Vec<(AnyElement, Option<f32>)>) -> gpui::Div {
    let mut row = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(38.))
        .px(px(16.))
        .border_t_1()
        .border_color(t.line);
    for (cell, w) in cells {
        row = row.child(width(div().min_w_0(), w).child(cell));
    }
    row
}

fn width(d: gpui::Div, w: Option<f32>) -> gpui::Div {
    match w {
        Some(w) => d.w(px(w)).flex_none(),
        None => d.flex_1(),
    }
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
