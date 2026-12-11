//! Home's Containers section (direction D, `doze_desk::containers::glance`), under the stacks and over the machine
//! line, outside the stacks' scroll so it stays in view however many stacks there are: the engine's pulse (its
//! state and clock, VM memory and CPU with their last minutes), "All N" to the Containers tab, then up to four
//! containers drawn with the Containers screen's own row. With no engine, one line of invitation.

use std::rc::Rc;

use doze_desk::containers::doors::Door;
use doze_desk::containers::glance::{Glance, GlanceRow};
use doze_desk::containers::vitals::{Meter, Vitals};
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::{LibraryEvent, LibraryView};
use crate::containers::list::{Shape, address_width, column_width, row_el};
use crate::kit::{chip_of, dot_tone, s};
use crate::theme::{Tokens, ty};
use crate::widgets::tip;

/// The page's side margin, as the head and the stacks' table have it.
const EDGE: f32 = 28.;

fn title(t: &Tokens) -> gpui::Div {
    div()
        .flex_none()
        .text_size(px(ty::MD_UP))
        .font_weight(ty::HEADING)
        .text_color(t.bright)
        .child("Containers")
}

/// "All 5  ⇧⌘C": the Containers tab.
fn all(t: &Tokens, n: usize, cx: &mut Context<LibraryView>) -> impl IntoElement {
    div()
        .id("glance-all")
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .text_size(px(ty::SM_UP))
        .font_weight(ty::MEDIUM)
        .text_color(t.accent)
        .cursor_pointer()
        .tooltip(tip(format!(
            "The Containers tab  {}",
            chip_of("Containers tab")
        )))
        .on_click(cx.listener(|_, _, _, cx| cx.emit(LibraryEvent::Door(Door::Containers))))
        .child(if n == 0 {
            "Open".to_owned()
        } else {
            format!("All {n}")
        })
        .child(
            div()
                .text_size(px(ty::XS))
                .text_color(t.dim)
                .child(chip_of("Containers tab")),
        )
}

/// One of the engine's figures on a line: its name, its value, its last minutes.
fn meter(t: &Tokens, m: &Meter, i: usize) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        // Asleep, the figure is the daemon alone: the header already says the engine is asleep.
        .child(
            div()
                .text_color(t.dim)
                .child(if m.k == "Engine asleep" { "costs" } else { m.k }),
        )
        .child(
            div()
                .text_color(t.bright)
                .font_features(ty::tabular())
                .child(s(&m.v)),
        )
        .when(m.points.len() > 1, |d| {
            d.child(
                div()
                    .relative()
                    .w(px(72.))
                    .h(px(16.))
                    .child(crate::instance::spark(
                        Rc::new(m.points.clone()),
                        m.lo,
                        m.hi.max(m.lo + 1.0),
                        t.cat(i),
                    )),
            )
        })
}

/// The header: Containers, the engine's pulse, All N.
fn header(t: &Tokens, pulse: &Vitals, n: usize, cx: &mut Context<LibraryView>) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(16.))
        .px(px(16.))
        .py(px(10.))
        .text_size(px(ty::SM))
        .whitespace_nowrap()
        .child(title(t))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .child(div().size(px(7.)).rounded_full().bg(dot_tone(t, pulse.dot)))
                .child(
                    div()
                        .text_color(t.text)
                        .child(s(&format!("engine {}", pulse.state))),
                ),
        )
        .children(
            pulse
                .meters
                .iter()
                .filter(|m| m.k != "Disk")
                .enumerate()
                .map(|(i, m)| meter(t, m, i)),
        )
        .child(div().flex_1())
        .child(all(t, n, cx))
}

fn rows(
    t: &Tokens,
    rows: &[GlanceRow],
    (asleep, selected): (bool, Option<&str>),
    cx: &mut Context<LibraryView>,
) -> Vec<AnyElement> {
    let addr_w = address_width(rows.iter().map(|r| &r.row));
    let name_w = column_width(
        rows.iter().map(|r| r.row.name.as_str()),
        (ty::MD, 0.62),
        (60., 240.),
    );
    let part_w = column_width(
        rows.iter().map(|r| r.part.as_str()),
        (ty::SM_UP, 0.56),
        (60., 260.),
    );
    rows.iter()
        .map(|g| {
            let (e, name) = (cx.entity(), g.row.name.clone());
            let open: crate::kit::Click = Box::new(move |_, _, cx| {
                e.update(cx, |_, cx| cx.emit(LibraryEvent::Container(name.clone())));
            });
            let shape = Shape {
                name_w,
                addr_w,
                selected: selected
                    == Some(doze_desk::containers::glance::key(&g.row.name).as_str()),
                part: Some((&g.part, part_w)),
                dimmed: asleep,
            };
            row_el(t, &g.row, &shape, open, None)
        })
        .collect()
}

fn card(t: &Tokens) -> gpui::Div {
    div()
        .debug_selector(|| "home-containers".into())
        .flex()
        .flex_col()
        .flex_none()
        .mx(px(EDGE))
        .mt(px(12.))
        .rounded(px(10.))
        .border_1()
        .border_color(t.line)
        .bg(t.panel)
        .overflow_hidden()
}

/// The section.
pub(super) fn section(t: &Tokens, v: &LibraryView, cx: &mut Context<LibraryView>) -> AnyElement {
    match &v.glance {
        Glance::Invite(words) => card(t)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .px(px(16.))
                    .py(px(10.))
                    .text_size(px(ty::SM_UP))
                    .whitespace_nowrap()
                    .child(title(t))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_color(t.dim)
                            .child(s(words)),
                    )
                    .child(all(t, 0, cx)),
            )
            .into_any_element(),
        Glance::Engine {
            pulse,
            asleep,
            all,
            rows: list,
        } => card(t)
            .child(header(t, pulse, *all, cx))
            .children(rows(t, list, (*asleep, v.selected.as_deref()), cx))
            .into_any_element(),
    }
}
