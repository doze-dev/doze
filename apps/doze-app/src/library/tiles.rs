//! Home's four tiles (`doze_desk::pulse::Tiles`): Running now with its split bar, Asleep ready on use, Woken today
//! with a bar an hour, Containers. Four across; two by two where the window is narrow. While something needs the
//! person they shrink to one line each (`compact`). The Containers tile opens the Containers tab.

use doze_desk::containers::doors::Door;
use doze_desk::pulse::tiles::{FREE_SAID, Holder, Part, Tiles};
use gpui::{AnyElement, Context, Hsla, IntoElement, div, prelude::*, px, relative};

use super::page::{SIDE, frame};
use super::{LibraryEvent, LibraryView};
use crate::kit::s;
use crate::theme::{Tokens, mix, ty};

/// Narrower than this, the tiles go two by two.
const FOUR_ACROSS: f32 = 960.;

fn nowrap(d: gpui::Div) -> gpui::Div {
    d.min_w_0()
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
}

fn part_ink(t: &Tokens, h: Holder) -> Hsla {
    match h {
        Holder::Stacks => t.accent,
        Holder::App => mix(t.text, t.dim, 50.),
        Holder::Engine => t.cool,
    }
}

/// A tile: its name, its figure and the words beside it, then what it adds.
fn tile(
    t: &Tokens,
    id: &'static str,
    (key, value, sub): (&str, &str, &str),
) -> gpui::Stateful<gpui::Div> {
    frame(t)
        .id(id)
        .flex_1()
        .min_w_0()
        .gap(px(10.))
        .px(px(20.))
        .py(px(18.))
        .child(nowrap(div()).text_color(t.dim).child(s(key)))
        .child(
            nowrap(div())
                .flex()
                .items_baseline()
                .gap(px(8.))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(ty::STAT))
                        .line_height(px(ty::LH_34))
                        .font_weight(ty::SEMIBOLD)
                        .font_features(ty::tabular())
                        .text_color(t.bright)
                        .child(s(if value.is_empty() { "…" } else { value })),
                )
                .child(nowrap(div()).text_color(t.dim).child(s(sub))),
        )
}

fn split(t: &Tokens, parts: &[Part]) -> gpui::Div {
    let all: u64 = parts.iter().map(|p| p.bytes).sum();
    let mut bar = div()
        .flex()
        .h(px(6.))
        .rounded(px(3.))
        .overflow_hidden()
        .gap(px(2.));
    #[allow(clippy::cast_precision_loss)] // WHY: a share of a bar's width
    for p in parts.iter().filter(|p| p.bytes > 0) {
        bar = bar.child(
            div()
                .h_full()
                .w(relative(p.bytes as f32 / all.max(1) as f32))
                .bg(part_ink(t, p.holder)),
        );
    }
    bar
}

fn legend(t: &Tokens, parts: &[Part]) -> gpui::Div {
    nowrap(div())
        .flex()
        .gap(px(14.))
        .text_size(px(ty::SM))
        .text_color(t.dim)
        .children(parts.iter().map(|p| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(5.))
                .child(div().size(px(7.)).rounded_full().bg(part_ink(t, p.holder)))
                .child(s(&p.said))
        }))
}

/// A quiet line at a tile's foot, when there is one to say.
fn note(t: &Tokens, words: &str) -> Option<gpui::Div> {
    (!words.is_empty()).then(|| {
        nowrap(div())
            .text_size(px(ty::SM))
            .text_color(t.dim)
            .child(s(words))
    })
}

fn running(t: &Tokens, x: &Tiles) -> AnyElement {
    let r = &x.running;
    tile(t, "tile-running", ("Running now", &r.total, &r.cpu))
        .child(split(t, &r.parts))
        .child(legend(t, &r.parts))
        .children(note(t, &r.note))
        .children(note(t, &r.was))
        .into_any_element()
}

fn asleep(t: &Tokens, x: &Tiles) -> AnyElement {
    let a = &x.asleep;
    let mut el = tile(t, "tile-asleep", ("Asleep, ready on use", &a.count, &a.sub));
    if let Some(free) = &a.free {
        el = el
            .child(
                nowrap(div())
                    .flex()
                    .gap(px(4.))
                    .text_color(t.text)
                    .child(FREE_SAID.0)
                    .child(
                        div()
                            .text_color(t.good)
                            .font_weight(ty::MEDIUM)
                            .child(s(free)),
                    )
                    .child(FREE_SAID.1),
            )
            .child(
                nowrap(div())
                    .text_size(px(ty::SM))
                    .text_color(t.dim)
                    .child("From each one's memory when it last ran."),
            );
    }
    el.children(note(t, &a.at)).into_any_element()
}

fn bars(t: &Tokens, hours: &[u32]) -> gpui::Div {
    let top = hours.iter().copied().max().unwrap_or(0).max(1);
    #[allow(clippy::cast_precision_loss)] // WHY: a bar's height out of 28 px
    let h = |n: u32| {
        if n == 0 {
            2.
        } else {
            (n as f32 / top as f32 * 28.).max(3.)
        }
    };
    div()
        .flex()
        .items_end()
        .gap(px(3.))
        .h(px(28.))
        .children(hours.iter().map(|n| {
            div().flex_1().h(px(h(*n))).rounded(px(2.)).bg(if *n == 0 {
                t.line
            } else {
                mix(t.cool, t.panel, 75.)
            })
        }))
}

fn woken(t: &Tokens, x: &Tiles) -> AnyElement {
    let w = &x.woken;
    tile(t, "tile-woken", (&w.title, &w.count, &w.sub))
        .child(bars(t, &w.bars))
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .child(s(&w.from))
                .child("now"),
        )
        .into_any_element()
}

fn containers(t: &Tokens, x: &Tiles, cx: &mut Context<LibraryView>) -> AnyElement {
    let c = &x.containers;
    let mut el = tile(t, "tile-containers", ("Containers", &c.count, &c.sub))
        .cursor_pointer()
        .hover(|d| d.border_color(t.line2))
        .on_click(cx.listener(|_, _, _, cx| cx.emit(LibraryEvent::Door(Door::Containers))));
    if !c.line.is_empty() {
        el = el.child(nowrap(div()).text_color(t.text).child(s(&c.line)));
    }
    el = el.children(note(t, &c.shared));
    if let Some(d) = &c.docker {
        el = el.child(
            nowrap(div())
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .child(div().flex_none().size(px(7.)).rounded_full().bg(if d.calm {
                    t.good
                } else {
                    t.warn
                }))
                .child(s(&d.text)),
        );
    }
    el.into_any_element()
}

/// The four, four across or two by two.
pub(super) fn tiles(
    t: &Tokens,
    x: &Tiles,
    width: f32,
    cx: &mut Context<LibraryView>,
) -> impl IntoElement {
    grid(
        [
            running(t, x),
            asleep(t, x),
            woken(t, x),
            containers(t, x, cx),
        ],
        width,
    )
}

/// Four across when wide, two by two below.
fn grid<E: IntoElement>(four: [E; 4], width: f32) -> gpui::Div {
    let row = || div().flex().gap(px(12.)).items_stretch();
    let mut out = div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .px(px(SIDE))
        .pt(px(24.));
    if width > FOUR_ACROSS {
        out = out.child(row().children(four));
    } else {
        let mut it = four.into_iter();
        let (a, b, c, d) = (it.next(), it.next(), it.next(), it.next());
        out = out
            .child(row().children(a).children(b))
            .child(row().children(c).children(d));
    }
    out
}

/// One line each, while something needs the person.
pub(super) fn compact(t: &Tokens, x: &Tiles, width: f32) -> impl IntoElement {
    let r = &x.running;
    let running_sub = r
        .parts
        .iter()
        .map(|p| p.said.as_str())
        .chain((!r.was.is_empty()).then_some(r.was.as_str()))
        .collect::<Vec<_>>()
        .join(" · ");
    let asleep_sub = x.asleep.line.clone();
    let four = [
        ("Running now", r.total.clone(), running_sub),
        ("Asleep, ready on use", x.asleep.count.clone(), asleep_sub),
        (
            x.woken.title.as_str(),
            x.woken.count.clone(),
            x.woken.sub.clone(),
        ),
        (
            "Containers",
            x.containers.count.clone(),
            x.containers.sub.clone(),
        ),
    ];
    grid(
        four.map(|(k, v, sub)| {
            frame(t)
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .px(px(18.))
                .py(px(14.))
                .child(nowrap(div()).text_color(t.dim).child(s(k)))
                .child(
                    nowrap(div())
                        .text_size(px(ty::XL))
                        .font_weight(ty::SEMIBOLD)
                        .text_color(t.bright)
                        .child(s(if v.is_empty() { "…" } else { &v })),
                )
                .child(
                    nowrap(div())
                        .text_size(px(ty::SM))
                        .text_color(t.dim)
                        .child(s(&sub)),
                )
        }),
        width,
    )
}
