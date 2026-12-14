//! The overview's right column: the vitals charts, or why there are none, and the module's blocks after them.

use doze_desk::page::instance::InstancePage;
use doze_desk::page::parts::Chart;
use gpui::{AnyElement, Hsla, IntoElement, SharedString, div, prelude::*, px};
use gpui_component::chart::AreaChart;

use super::extends;
use crate::instance::ui::{card, heading, text};
use crate::theme::{Tokens, alpha, ty};

/// The charts on the right, or why there are none.
pub(super) fn charts(t: &Tokens, p: &InstancePage) -> Vec<AnyElement> {
    // Go says only this, whatever the state: its "Off: nothing runs…" line asks for a look word ("disabled") that no
    // look has, so it never shows.
    let Some(v) = &p.vitals else {
        return vec![
            card(t)
                .child(heading(t, "Vitals", None))
                .child(div().text_color(t.dim).child("no readings yet"))
                .into_any_element(),
        ];
    };
    let mut out = vec![
        // The ramp's first three: a count is a category of line, not a status (green read as "healthy").
        chart_card(t, "Memory", "ram", &v.ram, t.cat(0), 90.),
        chart_card(t, "CPU", "cpu", &v.cpu, t.cat(1), 90.),
        chart_card(t, "Connections", "conns", &v.conns, t.cat(2), 70.),
    ];
    out.extend(extends(t, p, "vitals"));
    out
}

/// One vital: the latest reading as the figure, and an area of the last minutes with a hover that reads any moment.
pub(crate) fn chart_card(
    t: &Tokens,
    title: &str,
    id: &'static str,
    c: &Chart,
    color: Hsla,
    height: f32,
) -> AnyElement {
    let n = c.points.len();
    let area_el = hover(t, title, id, c);
    card(t)
        .child(heading(t, &format!("{title} · last {}", c.span), None))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(ty::FIGURE))
                        .font_weight(ty::SEMIBOLD)
                        .text_color(t.bright)
                        .font_features(ty::tabular())
                        .child(text(&c.now)),
                )
                .child(
                    div()
                        .min_w_0()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_color(t.dim)
                        .child(text(&c.sub)),
                ),
        )
        .child(
            div()
                .flex()
                .gap(px(8.))
                .w_full()
                .when(n > 1, |d| {
                    d.child(scale(
                        t,
                        short(id, c.hi.max(c.lo + 1.0)),
                        short(id, c.lo),
                        height,
                    ))
                })
                .child(
                    div()
                        .relative()
                        .h(px(height))
                        .flex_1()
                        .min_w_0()
                        .when(n > 1, |d| {
                            d.child(area(
                                std::rc::Rc::new(c.points.clone()),
                                c.lo,
                                c.hi.max(c.lo + 1.0),
                                color,
                            ))
                        })
                        .child(
                            div()
                                .absolute()
                                .top(px(0.))
                                .left(px(0.))
                                .size_full()
                                .child(area_el),
                        ),
                ),
        )
        .into_any_element()
}

/// A scale's figure, short: the unit is the card's ("cores" is in its figure).
fn short(id: &str, v: f64) -> String {
    match id {
        "ram" => doze_display::bytes_label(v),
        "cpu" => doze_display::cores_unit(v),
        "pct" => doze_desk::containers::live::percent(v),
        "rate" => doze_desk::containers::live::rate(v),
        _ => doze_display::count(v),
    }
}

/// A light scale beside a chart: its top and bottom readings, as the module console's charts have.
fn scale(t: &Tokens, high: String, low: String, height: f32) -> gpui::Div {
    let small = |s: String| {
        div()
            .text_size(px(ty::XS))
            .text_color(t.dim)
            .font_features(ty::tabular())
            .whitespace_nowrap()
            .child(text(&s))
    };
    div()
        .flex()
        .flex_col()
        .w(px(40.))
        .flex_none()
        .justify_between()
        .items_end()
        .h(px(height))
        .child(small(high))
        .child(small(low))
}

/// The chart's hover, which reads any moment (gpui-component's area chart, drawn clear over `area`), or why there
/// is no chart yet.
fn hover(t: &Tokens, title: &str, id: &'static str, c: &Chart) -> AnyElement {
    let n = c.points.len();
    let label: fn(f64) -> String = match id {
        "ram" => doze_display::bytes_label,
        "cpu" => |v| format!("{} cores", doze_display::cores_unit(v)),
        "pct" => doze_desk::containers::live::percent,
        "rate" => doze_desk::containers::live::rate,
        _ => doze_display::count,
    };
    let data: Vec<(usize, f64)> = c.points.iter().copied().enumerate().collect();
    // When each reading was taken, when the chart says (a container's); else a second apart, the last now.
    let stamps = std::rc::Rc::new(c.ago.clone());
    if n > 1 {
        calm(AreaChart::new(data))
            .id(id)
            .x(move |(i, _)| {
                SharedString::from(stamps.get(*i).cloned().unwrap_or_else(|| ago(n - 1 - i)))
            })
            .y(|(_, v)| *v)
            .stroke(gpui::transparent_black())
            .fill(gpui::transparent_black())
            .linear()
            .x_axis(false)
            .grid(false)
            .y_padding(3., 3.)
            .y_domain(c.lo, c.hi.max(c.lo + 1.0))
            .name(title.to_owned())
            .tooltip_value(move |_, _, v| SharedString::from(label(v)))
            .into_any_element()
    } else {
        div()
            .text_size(px(ty::XS))
            .text_color(t.dim)
            .child("no readings yet")
            .into_any_element()
    }
}

/// How long before now reading `back` was taken, a second apart: `now`, `12s ago`, `3m 05s ago`.
fn ago(back: usize) -> String {
    match back {
        0 => "now".to_owned(),
        s if s < 60 => format!("{s}s ago"),
        s => format!("{}m {:02}s ago", s / 60, s % 60),
    }
}

/// Go's chart's drawing width: its SVG's viewBox is 400 wide, fitted (`meet`) and centred in the card, so a card wider
/// than that has the chart inset from both sides, and a narrower one scales it down.
const VIEW_W: f32 = 400.;

/// The area as Go's chart drew it: a 2px line over a fill of the same colour, a little in from the top and bottom.
/// (gpui-component's area chart strokes 1px, too faint in the light themes; it is laid over this for its hover.)
fn area(points: std::rc::Rc<Vec<f64>>, lo: f64, hi: f64, color: Hsla) -> AnyElement {
    area_in(points, lo, hi, color, Some(VIEW_W))
}

/// A small area filling its whole box, for a figure in a narrow column (the Containers tab's engine corner).
pub(crate) fn spark(points: std::rc::Rc<Vec<f64>>, lo: f64, hi: f64, color: Hsla) -> AnyElement {
    area_in(points, lo, hi, color, None)
}

/// [`area`], fitted into `view_w` as Go's chart was, or filling the box when there is none.
fn area_in(
    points: std::rc::Rc<Vec<f64>>,
    lo: f64,
    hi: f64,
    color: Hsla,
    view_w: Option<f32>,
) -> AnyElement {
    gpui::canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let (bw, bh) = (f32::from(b.size.width), f32::from(b.size.height));
            let scale = view_w.map_or(1., |vw| (bw / vw).min(1.));
            let (w, h) = (view_w.map_or(bw, |vw| vw * scale), bh * scale);
            let (ox, oy) = ((bw - w) / 2., (bh - h) / 2.);
            let span = (hi - lo).max(f64::EPSILON);
            let last = points.len().saturating_sub(1).max(1) as f32;
            let at = |i: usize, v: f64| {
                let x = ox + i as f32 / last * w;
                let y = oy + h - ((v - lo) / span) as f32 * (h - 6. * scale) - 3. * scale;
                gpui::point(b.origin.x + px(x), b.origin.y + px(y))
            };
            let floor = b.origin.y + px(oy + h);
            let line: Vec<gpui::Point<gpui::Pixels>> =
                points.iter().enumerate().map(|(i, v)| at(i, *v)).collect();
            let (Some(first), Some(end)) = (line.first().copied(), line.last().copied()) else {
                return;
            };
            let mut fill = gpui::PathBuilder::fill();
            let mut poly = line.clone();
            poly.push(gpui::point(end.x, floor));
            poly.push(gpui::point(first.x, floor));
            fill.add_polygon(&poly, true);
            if let Ok(p) = fill.build() {
                window.paint_path(p, alpha(color, 0.12));
            }
            let mut stroke = gpui::PathBuilder::stroke(px(2. * scale));
            stroke.add_polygon(&line, false);
            if let Ok(p) = stroke.build() {
                window.paint_path(p, color);
            }
        },
    )
    .absolute()
    .top(px(0.))
    .left(px(0.))
    .size_full()
    .into_any_element()
}

/// Glanced at, a chart neither draws its data in nor answers the pointer (`motion::still`).
fn calm(
    c: AreaChart<(usize, f64), SharedString, f64>,
) -> AreaChart<(usize, f64), SharedString, f64> {
    let still = crate::motion::still();
    c.interactive(!still).appear(!still)
}
