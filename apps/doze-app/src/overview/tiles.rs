//! The Tiles view (the Tiles board): a tile per service under its group, four across (three, then two, as the window
//! narrows), each with its dot, name, pin and switch, its word and why, its memory and address. Also the row parts the
//! List shares: the dot, the switch, the word's tone, the filter box.

use doze_desk::overview::Row;
use doze_desk::still_runs::STILL_RUNS;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::OverviewView;
pub(super) use super::toolbar::filter;
use doze_display::Look;

use crate::instance::ui::state_mark;
use crate::kit::{s, word_line};
use crate::outward::Probe as _;
use crate::theme::{Tokens, mix, ty};
use crate::widgets::{dot, icon, sleep_switch, small_heading, tip};
use doze_desk::overview::titles;

/// Tiles to a row at the window's width.
pub(super) fn per_row(v: &OverviewView) -> usize {
    match v.width {
        w if w <= 860. => 2,
        w if w <= 1100. => 3,
        _ => 4,
    }
}

/// The row's mark: the same as the sidebar's and the instance head's (`ui::state_mark`), from the words' look. Go's rows
/// drew one dot for off, paused, failed and crashing alike where its sidebar drew ○, ⊘ and ✗; here every surface draws
/// the one vocabulary.
pub(crate) fn row_dot(t: &Tokens, r: &Row) -> AnyElement {
    let trouble = r.trouble && r.kind != "task";
    match Look::of_word(r.look.word) {
        Some(l) => state_mark(t, Some(l), trouble, 8.),
        None if trouble => dot(t.bad).into_any_element(),
        None if r.look.word == STILL_RUNS => dot(t.warn).into_any_element(),
        None => dot(t.dim).into_any_element(),
    }
}

/// The word's tone (`wordTone`): the look's own, as every surface draws it; red in trouble; a verb in flight cool.
pub(crate) fn word_tone(t: &Tokens, r: &Row) -> gpui::Hsla {
    if r.trouble {
        return t.bad;
    }
    match Look::of_word(r.look.word) {
        Some(l) => t.tone(l.tone()),
        None if r.look.word == "ready" => t.accent,
        // Its stack is down.
        None if r.look.word == STILL_RUNS => t.warn,
        // Any other word takes the line's own colour, as `wordTone` gave it no class.
        None => t.dim,
    }
}

/// Whether the row's switch is off because the service is asleep (up, and the next connection wakes it), which the
/// switch draws in the cool colour with a moon. Off for any other reason (a stopped stack's row, a service turned off
/// or failed) is the grey off switch: those do not wake on use.
fn asleep(r: &Row) -> bool {
    !r.on && !r.down && !r.off && Look::of_word(r.look.word) == Some(Look::Asleep)
}

/// The row's switch (`Switch`): Run for a task, ⊘ when paused in doze.hcl, else the switch; off for a down row, and
/// off in the cool colour with a moon for a sleeping one ([`asleep`]).
/// It shows the state the daemon last said, never where a click is taking it (Go: no optimistic flip): a click sends
/// the verb, and the switch moves when the daemon's update arrives. `stack` keeps one stack's knobs apart from
/// another's.
pub(super) fn row_switch(
    t: &Tokens,
    r: &Row,
    (stack, turning): (&str, bool),
    cx: &mut Context<OverviewView>,
) -> AnyElement {
    let n = r.name.clone();
    // Nothing here turns it on or off for the other stacks: the mark stands where the switch would. A list and the grid
    // have a column that says which one it is.
    if !r.shared.is_empty() {
        return crate::shared_mark::pill(t, &r.name, "").into_any_element();
    }
    if turning {
        return turning_switch(t, r);
    }
    // The switch is not a press on the tile: it neither selects it nor counts towards a double click (Go stops it).
    let say = cx.listener(move |this, _, _, cx| {
        cx.stop_propagation();
        this.toggle_row(&n, cx);
    });
    let id = gpui::SharedString::from(format!("sw-{}", r.name));
    if r.kind == "task" {
        if r.down {
            return div().into_any_element();
        }
        let label = if matches!(Look::of_word(r.look.word), Some(Look::Done | Look::Failed)) {
            "Run again"
        } else {
            "Run"
        };
        return div()
            .id(id)
            .flex_none()
            .h(px(24.))
            .px(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(t.accent)
            .flex()
            .items_center()
            .text_size(px(ty::XS))
            .font_weight(ty::SEMIBOLD)
            .text_color(t.accent)
            .child(label)
            .probe(format!("run-{}", r.name), label)
            .map(|d| {
                if r.frozen {
                    d.opacity(0.4).tooltip(tip(titles::switch(r)))
                } else {
                    d.hover(|d| d.bg(t.sel)).on_click(say)
                }
            })
            .into_any_element();
    }
    if r.paused && !r.down {
        return lock(t, id, r.look.glyph).into_any_element();
    }
    div()
        .id(id)
        .flex_none()
        .child(sleep_switch(
            t,
            &format!("{stack}/{}", r.name),
            r.on,
            asleep(r),
            r.off || r.frozen,
        ))
        .tooltip(tip(titles::switch(r)))
        .when(!r.frozen, |d| d.cursor_pointer().on_click(say))
        .probe(
            format!("sw-{}", r.name),
            format!("{} is {}", r.name, r.look.word),
        )
        .into_any_element()
}

/// The stack's action this row asked for (a stopped stack's switch: up, with this one) is under way: a spinner where
/// the switch is, the switch's size, so nothing beside it moves.
fn turning_switch(t: &Tokens, r: &Row) -> AnyElement {
    div()
        .id(gpui::SharedString::from(format!("sw-{}", r.name)))
        .flex_none()
        .w(px(34.))
        .h(px(18.))
        .flex()
        .items_center()
        .justify_center()
        .child(crate::widgets::spinner(
            gpui::SharedString::from(format!("spin-{}", r.name)),
            14.,
            t.cool,
        ))
        .probe(format!("sw-{}", r.name), format!("{} is starting", r.name))
        .into_any_element()
}

/// A group's heading over its tiles (`.gl`): the title and what it is.
fn group_head(t: &Tokens, title: &str, what: &str) -> impl IntoElement {
    let title = format!(
        "{}{}",
        title.get(..1).unwrap_or(""),
        title.get(1..).unwrap_or("").to_lowercase()
    );
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .mx(px(28.))
        .mb(px(12.))
        .child(small_heading(&title, ty::XS, ty::BOLD, t.dim))
        .child(
            div()
                .text_size(px(ty::XS))
                .text_color(t.dim)
                .opacity(0.8)
                .child(s(what)),
        )
}

/// The tile's top line: dot, name, pin, switch.
fn tile_top(
    t: &Tokens,
    r: &Row,
    (dim, stack, keys, turning): (bool, &str, (Option<&gpui::FocusHandle>, bool), bool),
    cx: &mut Context<OverviewView>,
) -> impl IntoElement {
    let name = div()
        .text_size(px(ty::MD_UP))
        .font_weight(ty::HEADING)
        .text_color(if dim { t.dim } else { t.bright })
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(s(&r.name));
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .child(row_dot(t, r))
        .child(super::choose::name_ring(t, name, keys))
        .when(r.pinned, |d| d.child(icon("icons/pin.svg", 13., t.accent)))
        // The lock stands where the switch would (the mark by the name already says ⊘).
        .child(div().flex_1())
        .child(if r.shared.is_empty() {
            row_switch(t, r, (stack, turning), cx)
        } else {
            crate::shared_mark::pill(t, &r.name, &r.shared).into_any_element()
        })
}

/// The word, in its tone, and why: on two lines for a shared one in trouble, whose error stands nowhere else on the tile.
fn tile_state(t: &Tokens, r: &Row) -> impl IntoElement {
    let long = r.trouble && !r.shared.is_empty();
    div()
        .map(|d| {
            if long {
                d.line_clamp(2)
            } else {
                d.whitespace_nowrap()
            }
        })
        .overflow_hidden()
        .text_ellipsis()
        .text_color(t.dim)
        .child(word_line(r.look.word, word_tone(t, r), &[&r.because]))
}

/// One tile.
fn tile(
    t: &Tokens,
    r: &Row,
    (selected, stack, keys, turning): (bool, &str, (Option<&gpui::FocusHandle>, bool), bool),
    cx: &mut Context<OverviewView>,
) -> impl IntoElement {
    let shared = !r.shared.is_empty();
    // A shared one is no less there asleep: other stacks may be using it, and it has no switch to be off.
    let off = !r.on && r.kind != "task" && !shared;
    // As shell.css orders them: in trouble, then off (no fill, a dashed frame, even when selected), then selected. A
    // failed one is both: its red frame, dashed, and no fill (doze stopped trying; it waits for you).
    let (border, bg) = if r.trouble {
        // An unfilled tile is the page's own ground, opaque, so the shadow it lets go does not show through it.
        let fill = if off { t.bg } else { mix(t.bad, t.panel, 7.) };
        (mix(t.bad, t.line, 55.), fill)
    } else if off {
        (if selected { t.line2 } else { t.line }, t.bg)
    } else if selected {
        (t.line2, mix(t.accent, t.panel, 7.))
    } else if shared {
        (crate::shared_mark::border(t), t.panel)
    } else {
        (t.line, t.panel)
    };
    // Hover and selection ease over 120 ms (Go `.tile`'s transition); a red tile keeps its frame under the pointer.
    let hid = format!("tile/{stack}/{}", r.name);
    let border = if crate::motion::hovered(&hid) && !r.trouble {
        t.line2
    } else {
        border
    };
    let (border, b_moving) = crate::motion::colour(&format!("{hid}/border"), border);
    let (bg, g_moving) = crate::motion::colour(&format!("{hid}/bg"), bg);
    // Awake is lifted, asleep is flat: the shadow eases away as the tile falls asleep (120 ms, as a hover does).
    let (k, l_moving) = crate::motion::lift(&hid, if off { 0.0 } else { 1.0 });
    let name = r.name.clone();
    let el = div()
        .id(gpui::SharedString::from(format!("tile-{}", r.name)))
        .flex()
        .flex_col()
        .gap(px(8.))
        .flex_1()
        .min_w_0()
        .min_h(px(112.))
        .pt(px(16.))
        .px(px(18.))
        .pb(px(14.))
        .rounded(px(12.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .shadow(t.lift_at(k))
        .when(off, |d| d.border_dashed())
        .child(crate::motion::tick(b_moving || g_moving || l_moving))
        .child(tile_top(t, r, (off && !selected, stack, keys, turning), cx))
        .child(tile_state(t, r))
        .child(super::foot::tile_foot(t, r, cx))
        .probe(format!("tile-{}", r.name), r.name.clone())
        .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
            this.select(&name, cx);
            if ev.click_count() > 1 {
                this.open(&name, None, cx);
            }
        }));
    crate::motion::track(el, &hid)
}

/// The view: the filter, then each group's tiles.
pub(super) fn view(
    t: &Tokens,
    v: &OverviewView,
    cx: &mut Context<OverviewView>,
) -> impl IntoElement {
    let per = per_row(v);
    let shown: Vec<&str> = v.shown().iter().map(|r| r.name.as_str()).collect();
    let mut body = div()
        .id("tiles")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&v.tiles_scroll);
    if v.home.groups.is_empty() && v.home.stopped.is_none() {
        body = body.child(div().mx(px(28.)).text_color(t.dim).child(
            "doze.hcl declares nothing yet: add an app or a container to it, and it shows here.",
        ));
    }
    for g in &v.home.groups {
        let rows: Vec<&Row> = g
            .rows
            .iter()
            .filter(|r| shown.contains(&r.name.as_str()))
            .collect();
        if rows.is_empty() {
            continue;
        }
        body = body.child(group_head(t, g.title, g.what));
        let mut grid = div().flex().flex_col().gap(px(14.)).mx(px(28.)).mb(px(26.));
        for chunk in rows.chunks(per) {
            let mut line = div().flex().gap(px(14.));
            for r in chunk {
                line = line.child(tile(
                    t,
                    r,
                    (
                        v.selected.as_deref() == Some(r.name.as_str()),
                        v.home.key.as_str(),
                        v.name_keys(&r.name),
                        v.turning.contains(&r.name),
                    ),
                    cx,
                ));
            }
            for _ in chunk.len()..per {
                // The empty places are framed as a tile is (padding and border), so every tile is the same width.
                line = line.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px(px(18.))
                        .border_1()
                        .border_color(gpui::transparent_black()),
                );
            }
            grid = grid.child(line);
        }
        body = body.child(grid);
    }
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(filter(t, v, cx))
        .child(body)
}

/// `.lock`: the glyph in a dashed pill the size of a switch (34×18), titled "enabled = false in doze.hcl: only the
/// file brings it back". A tile's and the instance head's paused switch.
pub(crate) fn lock(
    t: &Tokens,
    id: impl Into<gpui::ElementId>,
    glyph: &'static str,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .tooltip(tip(titles::LOCK))
        .flex_none()
        .w(px(34.))
        .h(px(18.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(9.))
        .border_1()
        .border_dashed()
        .border_color(t.line2)
        .text_size(px(ty::BASE))
        .text_color(t.dim)
        .child(glyph)
}
