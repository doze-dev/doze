//! The Containers list's head beyond its title (owner, 2026-12-12): the status filters, each with its count and each
//! only when it has something (`doze_desk::containers::order`), beside Clear exited; and the columns' headers, Name,
//! Memory and Created ordering the rows inside their groups (pressed again, the other way round).

use doze_desk::containers::order::{SortBy, chips};
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::ContainersView;
use super::list::{ADDR_MIN, CREATED_W, Cols, MEM_W, NAME_W, STATE_W, SWITCH_W};
use crate::kit::{Btn, btn, s};
use crate::theme::{Tokens, ty};

/// The filters and Clear exited, when there is either.
pub(super) fn toolbar(
    t: &Tokens,
    v: &ContainersView,
    cx: &mut Context<ContainersView>,
) -> Option<gpui::Div> {
    let chips = chips(&v.state, v.arranged.0);
    let clear = doze_desk::containers::sheets::clear_label(&v.state).map(|label| {
        let e = cx.entity();
        btn(
            t,
            "ct-clear-exited",
            &label,
            "",
            Btn::Plain,
            Some(Box::new(move |_, _, cx| {
                e.update(cx, |v, cx| {
                    if let Some(d) = doze_desk::containers::sheets::clear_exited(&v.state) {
                        cx.emit(super::ContainersEvent::Ask(Box::new(d)));
                    }
                });
            })),
        )
    });
    if chips.is_empty() && clear.is_none() {
        return None;
    }
    let items: Vec<(AnyElement, bool, Option<crate::widgets::OnClick>)> = chips
        .into_iter()
        .map(|c| {
            let e = cx.entity();
            let click: crate::widgets::OnClick = Box::new(move |_, _, cx| {
                e.update(cx, |v, cx| {
                    v.arranged.0 = c.status;
                    v.refresh(cx);
                    cx.notify();
                });
            });
            (s(&c.label).into_any_element(), c.on, Some(click))
        })
        .collect();
    Some(
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .when(!items.is_empty(), |d| {
                d.child(crate::widgets::seg(t, "ct-status", 11., items))
            })
            .children(clear),
    )
}

fn sized(d: gpui::Div, w: Option<f32>, image_min: f32) -> gpui::Div {
    match w {
        Some(w) => d.w(px(w)).flex_none(),
        None => d.flex_1().min_w(px(image_min)),
    }
}

/// One header: its words, and when it orders the rows, its arrow and its click.
fn header(
    t: &Tokens,
    v: &ContainersView,
    (title, by): (&'static str, Option<SortBy>),
    right: bool,
    cx: &mut Context<ContainersView>,
) -> gpui::Stateful<gpui::Div> {
    let sort = v.arranged.1;
    let arrow = by.map_or("", |b| sort.arrow(b));
    let d = div()
        .id(SharedString::from(format!("ct-col-{title}")))
        .flex()
        .gap(px(3.))
        .when(right, |d| d.justify_end())
        .whitespace_nowrap()
        .text_color(if arrow.is_empty() { t.dim } else { t.text })
        .child(title)
        .when(!arrow.is_empty(), |d| d.child(arrow));
    match by {
        None => d,
        Some(b) => d
            .cursor_pointer()
            .hover(|d| d.text_color(t.bright))
            .on_click(cx.listener(move |v, _, _, cx| {
                v.arranged.1 = v.arranged.1.pressed(b);
                v.refresh(cx);
                cx.notify();
            })),
    }
}

/// The columns' headers, in the rows' widths so each stands over its column.
pub(super) fn columns(
    t: &Tokens,
    v: &ContainersView,
    Cols {
        addr: addr_w,
        image_min,
    }: Cols,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let cols: [(&'static str, Option<SortBy>, Option<f32>, bool); 9] = [
        ("", None, Some(10.), false),
        (
            SortBy::Name.title(),
            Some(SortBy::Name),
            Some(NAME_W),
            false,
        ),
        ("State", None, Some(STATE_W), false),
        ("Image", None, None, false),
        ("Address", None, Some(addr_w), false),
        (
            SortBy::Memory.title(),
            Some(SortBy::Memory),
            Some(MEM_W),
            true,
        ),
        (
            SortBy::Created.title(),
            Some(SortBy::Created),
            Some(CREATED_W),
            true,
        ),
        ("", None, Some(SWITCH_W), false),
        ("", None, Some(28.), false),
    ];
    let mut row = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(super::list::cell_gap(v.wide)))
        .px(px(17.))
        .mb(px(-8.))
        .text_size(px(ty::SM))
        .font_weight(ty::MEDIUM);
    // The name and the state give way in a narrow window, as the rows' do; in a wide one the state gives way to the
    // image's least (`list::image_width`).
    for (i, (title, by, w, right)) in cols.into_iter().enumerate() {
        if (i == 6 && !v.wide) || (matches!(i, 3 | 4) && !v.addressed) {
            continue;
        }
        let cell = sized(div().min_w_0().overflow_hidden(), w, image_min).child(header(
            t,
            v,
            (title, by),
            right,
            cx,
        ));
        let cell = match i {
            1 => cell
                .min_w(px(super::list::name_min(v.addressed)))
                .flex_shrink(1.),
            2 => cell.min_w(px(90.)).flex_shrink(1.),
            4 if !v.wide => cell.min_w(px(ADDR_MIN)).flex_shrink(1.),
            _ => cell,
        };
        row = row.child(cell);
    }
    row
}
