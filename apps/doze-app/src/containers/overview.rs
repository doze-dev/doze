//! A container page's Overview (storyboard app-07, with the owner's 2026-12-12 additions): its live charts across the
//! top (memory, CPU and network over the last minute, a service page's vitals cards), then Reach it and How it runs
//! on the left, the state card and What it said on the right. A sleeping container's charts are its last minute
//! awake; nothing here wakes it.

use doze_desk::containers::ContainerPage;
use gpui::{AnyElement, Context, SharedString, div, prelude::*, px};

use super::{ContainersView, parts};
use crate::instance::ui::{card, copy_link, heading};
use crate::kit::{mono, s};
use crate::theme::{Tokens, ty};

const SAID_LINES: usize = 3;

/// What it said: the last lines of its kept log, or why they could not be read.
fn log_lines(t: &Tokens, v: &ContainersView, name: &str, last: Option<usize>) -> gpui::Div {
    let body = match &v.log {
        Some((who, Ok(lines))) if who == name => {
            let from = last.map_or(0, |n| lines.len().saturating_sub(n));
            let shown: Vec<&String> = lines.iter().skip(from).collect();
            if shown.is_empty() {
                return div().text_color(t.dim).child("Nothing written yet.");
            }
            let zone = crate::instance::ui::zone().0;
            shown
                .into_iter()
                .map(|l| super::logs::stamped_line(t, l, zone, t.dim))
                .collect::<Vec<_>>()
        }
        Some((who, Err(why))) if who == name => {
            vec![div().text_color(t.dim).child(s(why)).into_any_element()]
        }
        _ => vec![div().text_color(t.dim).child("reading…").into_any_element()],
    };
    div().flex().flex_col().gap(px(4.)).children(body)
}

/// The charts in one row, each as wide as the others (side-by-side cards share a row); nothing before two readings.
fn charts(t: &Tokens, v: &ContainersView) -> Option<gpui::Div> {
    if v.charts.is_empty() {
        return None;
    }
    let cards: Vec<AnyElement> = v
        .charts
        .iter()
        .enumerate()
        .map(|(i, (k, c))| {
            let id = match *k {
                "Memory" => "ram",
                "CPU" => "pct",
                _ => "rate",
            };
            div()
                .flex_1()
                .min_w_0()
                .child(crate::instance::chart_card(t, k, id, c, t.cat(i), 64.))
                .into_any_element()
        })
        .collect();
    Some(div().flex().gap(px(14.)).children(cards))
}

/// The Overview.
pub(super) fn overview(
    t: &Tokens,
    v: &ContainersView,
    p: &ContainerPage,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let state = parts::facts_after(t, &p.page.card, Some(&p.page.sentence), &p.sleep, cx);
    let said = card(t)
        .child(heading(t, "What it said", None))
        .child(log_lines(t, v, &p.page.name, Some(SAID_LINES)));
    let col = |items: Vec<gpui::Div>| {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(14.))
            .children(items)
    };
    let runs = super::details::card(t, v, p, cx);
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .children(charts(t, v))
        .child(
            div()
                .flex()
                .gap(px(14.))
                .child(col(vec![reach(t, p, cx), runs]))
                .child(col(vec![state, said])),
        )
}

/// Reach it: its address first (docs/containers/addresses.md), each row with its Copy, and Open in browser for a web
/// server alone (its name, with its port only when no doze program holds the front door).
fn reach(t: &Tokens, p: &ContainerPage, cx: &mut Context<ContainersView>) -> gpui::Div {
    let open = p.page.open.clone().map(|url| {
        let said = url.clone();
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .pt(px(4.))
            .child(
                copy_link(t, SharedString::from("ct-open"), "Open in browser")
                    .on_click(move |_, _, cx| crate::outward::open_url(cx, &url)),
            )
            .child(mono(said, ty::SM, t.dim))
    });
    parts::facts(t, "Reach it", &p.reach, cx).children(open)
}
