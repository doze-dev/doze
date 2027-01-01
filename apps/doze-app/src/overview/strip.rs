//! The strip of figures under the head (`.strip`): memory with its share bar, cores, the instances by state,
//! connections and tasks; for a stopped stack, the strip that says what Up starts, or that doze.hcl has a mistake, with
//! the mistake shown where it is.

use doze_desk::overview::{ConfigError, Stopped, Vitals4};
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px, relative};

use super::{OverviewView, View};
use crate::kit::{Btn, btn, mono, s};
use crate::theme::{Tokens, mix, ty};
use crate::widgets::kbd_plain;

/// The strip: the four figures for a running stack, the down strip for a stopped one.
pub(super) fn strip(
    t: &Tokens,
    v: &OverviewView,
    width: f32,
    cx: &mut Context<OverviewView>,
) -> AnyElement {
    let fit = matches!(v.view, View::Map | View::Grid);
    let tight = v.view == View::List;
    match &v.home.stopped {
        Some(st) => {
            let mut col = div()
                .flex()
                .flex_col()
                .flex_none()
                .child(match v.starting(cx) {
                    Some((word, on)) => starting_strip(t, word, &on, tight).into_any_element(),
                    None if st.problem.is_empty() && v.still_runs() => {
                        left_strip(t, tight, cx).into_any_element()
                    }
                    None if !st.gone.is_empty() => gone_strip(t, st, tight, cx).into_any_element(),
                    None => down_strip(t, st, tight).into_any_element(),
                });
            if let Some(c) = &st.config {
                col = col.child(source_card(t, c));
            }
            col.into_any_element()
        }
        None => figures(t, &v.home.vitals, width < 960., tight, fit, v.lost()).into_any_element(),
    }
}

fn strip_box(t: &Tokens, tight: bool, fit: bool) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(36.))
        .mx(px(28.))
        .mb(px(if tight {
            0.
        } else if fit {
            18.
        } else {
            28.
        }))
        .pb(px(if fit { 18. } else { 22. }))
        .border_b_1()
        .border_color(t.line)
}

fn stat(t: &Tokens, value: &str, unit: &str, under: AnyElement, wide: bool) -> gpui::Div {
    let v = div()
        .flex()
        .items_baseline()
        .whitespace_nowrap()
        .child(
            div()
                .text_size(px(ty::FIGURE))
                .line_height(px(ty::LH_26))
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bright)
                .font_features(ty::tabular())
                .child(s(value)),
        )
        .child(
            div()
                .ml(px(6.))
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .child(s(unit)),
        );
    let st = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .min_w_0()
        .overflow_hidden()
        .child(v)
        .child(under);
    if wide { st.flex_1() } else { st.flex_none() }
}

fn under(t: &Tokens, text: &str) -> AnyElement {
    // A line high even when empty, so every figure's value sits on the same line.
    div()
        .min_h(px(18.))
        .text_size(px(ty::SM))
        .text_color(t.dim)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(s(text))
        .into_any_element()
}

/// `.strip`: memory with its share bar, cores, how many awake (and the rest by state), connections and tasks.
fn figures(
    t: &Tokens,
    v: &Vitals4,
    narrow: bool,
    tight: bool,
    fit: bool,
    lost: bool,
) -> impl IntoElement {
    let cores = v
        .cpu
        .total
        .split_whitespace()
        .next()
        .unwrap_or("0")
        .to_owned();
    let unit = if v.conns.open == 1 {
        "connection"
    } else {
        "connections"
    };
    let tasks = if v.conns.tasks.is_empty() {
        "through doze"
    } else {
        v.conns.tasks.as_str()
    };
    let mut row = strip_box(t, tight, fit)
        .when(narrow, |d| d.gap(px(20.)))
        .child(stat(t, &v.mem.total, "resident", memory(t, v), true));
    if !narrow {
        // The narrow board drops the cores figure.
        row = row.child(stat(t, &cores, "cores", under(t, &v.cpu.key), false));
    }
    row.child(stat(
        t,
        &v.state.awake.to_string(),
        if lost {
            "were awake"
        } else {
            doze_display::Look::Awake.word()
        },
        states(t, v),
        false,
    ))
    .child(stat(
        t,
        &v.conns.open.to_string(),
        unit,
        under(t, tasks),
        false,
    ))
    .id("strip")
    .when(lost, |d| {
        d.tooltip(crate::widgets::tip(
            doze_desk::overview::titles::STALE_STRIP,
        ))
    })
}

/// The memory figure's share bar (each instance its colour, biggest first) and the biggest few.
fn memory(t: &Tokens, v: &Vitals4) -> AnyElement {
    // The categorical ramp, not the status hues: a share is a category, never "good" or "warn".
    let [c1, c2, c3, c4] = t.cat;
    let colors = [c1, c2, c3, c4, t.dim];
    let parts = v.mem.shares.iter().zip(colors.iter().cycle());
    let bar = div()
        .flex()
        .w(px(220.))
        .max_w_full()
        .h(px(6.))
        .rounded(px(4.))
        .bg(t.track)
        .overflow_hidden()
        .children(parts.map(|(sh, c)| {
            div()
                .h_full()
                .w(relative((sh.part as f32).max(0.01)))
                .bg(*c)
        }));
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(bar)
        .child(under(t, &v.mem.key))
        .into_any_element()
}

/// Under the awake figure: the rest by state, each in its tone.
fn states(t: &Tokens, v: &Vitals4) -> AnyElement {
    let s8 = &v.state;
    let mut counts: Vec<AnyElement> = Vec::new();
    use doze_display::Look;
    // Every state but awake (the figure), in the words' own words: paused and failed are their own, as on the rows.
    let all = [
        (s8.dozing, Look::Dozing, t.warn),
        (s8.waking, Look::Waking, t.cool),
        (s8.asleep, Look::Asleep, t.dim),
        (s8.off, Look::Off, t.dim),
        (s8.paused, Look::Paused, t.dim),
        (s8.crashing, Look::Crashing, t.bad),
        (s8.failed, Look::Failed, t.bad),
        (s8.tainted, Look::Tainted, t.bad),
    ];
    for (n, look, c) in all.into_iter().filter(|(n, _, _)| *n > 0) {
        let word = look.word();
        if !counts.is_empty() {
            counts.push(div().child(" · ").into_any_element());
        }
        counts.push(
            div()
                .text_color(c)
                .child(s(&format!("{n} {word}")))
                .into_any_element(),
        );
    }
    if s8.shared > 0 {
        if !counts.is_empty() {
            counts.push(div().child(" · ").into_any_element());
        }
        // They run for other stacks too: Home counts them, once.
        counts.push(
            div()
                .child(s(&format!("{} shared, not counted here", s8.shared)))
                .into_any_element(),
        );
    }
    if counts.is_empty() {
        let all = if s8.awake > 0 {
            "everything awake"
        } else {
            "nothing running"
        };
        counts.push(div().child(all).into_any_element());
    }
    div()
        .flex()
        .text_size(px(ty::SM))
        .text_color(t.dim)
        .whitespace_nowrap()
        .children(counts)
        .into_any_element()
}

/// The strip of a stopped stack: that it is down, and what the switches start; or that doze.hcl has a mistake.
fn down_strip(t: &Tokens, st: &Stopped, tight: bool) -> gpui::Div {
    if !st.problem.is_empty() {
        return problem_strip(t, strip_box(t, tight, false), &st.problem);
    }
    let line = format!(
        "{} A service's own switch starts just it and what it needs. What has a port wakes on its own when something connects.",
        st.last_line
    );
    state_strip(t, ("Stopped", &st.when), &line, tight)
}

/// The strip of a stack whose files are gone: what is gone and where it was, whole, and the way to take it off the list.
fn gone_strip(t: &Tokens, st: &Stopped, tight: bool, cx: &mut Context<OverviewView>) -> gpui::Div {
    let remove = cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
        this.stack_act(doze_desk::act::StackAction::Remove, cx);
    });
    let remove = btn(
        t,
        "strip-remove",
        "Remove…",
        "",
        Btn::Plain,
        Some(Box::new(remove)),
    );
    let line = div()
        .text_size(px(ty::SM))
        .text_color(t.dim)
        .child(s(&st.gone));
    state_box(t, ("Stopped", &st.when), line.into_any_element(), tight).child(
        div()
            .debug_selector(|| "strip-remove".to_owned())
            .flex_none()
            .child(remove),
    )
}

/// The strip of a stack of which something still runs, its notice put away: the way to stop it stays.
fn left_strip(t: &Tokens, tight: bool, cx: &mut Context<OverviewView>) -> gpui::Div {
    let again = cx.listener(|this, _: &gpui::ClickEvent, _, cx| this.stop_again(cx));
    let label = doze_desk::attention::STOP_AGAIN;
    let again = btn(
        t,
        "strip-stop-again",
        label,
        "",
        Btn::Plain,
        Some(Box::new(again)),
    );
    let line = "What still runs says so below.";
    state_strip(t, ("Not all stopped", ""), line, tight).child(
        div()
            .debug_selector(|| "strip-stop-again".to_owned())
            .flex_none()
            .child(again),
    )
}

/// The strip of a stack on its way up (`word`) until its services can be listed, with what doze said last of it.
fn starting_strip(t: &Tokens, word: &str, on: &str, tight: bool) -> gpui::Div {
    let line = if on.is_empty() {
        "Its services are listed as they come up, each with what it waits for."
    } else {
        on
    };
    state_strip(t, (word, ""), line, tight)
}

/// A strip with a state for its figure: the state and a word beside it, and a line under them.
fn state_strip(t: &Tokens, said: (&str, &str), line: &str, tight: bool) -> gpui::Div {
    state_box(t, said, under(t, line), tight)
}

fn state_box(
    t: &Tokens,
    (state, beside): (&str, &str),
    line: AnyElement,
    tight: bool,
) -> gpui::Div {
    let v = div()
        .flex()
        .items_baseline()
        .child(
            div()
                .text_size(px(ty::FIGURE))
                .line_height(px(ty::LH_26))
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bright)
                .child(s(state)),
        )
        .child(
            div()
                .ml(px(6.))
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .child(s(beside)),
        );
    strip_box(t, tight, false).child(
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .flex_1()
            .min_w_0()
            .child(v)
            // Where a running stack's memory figure has its share bar (6 px, and the gap): the strip is as tall stopped
            // as running, so the services under it stay where they are when the stack goes up or down.
            .child(div().h(px(6.)).flex_none())
            .child(line),
    )
}

/// `.srccard`: the mistake where it is: the lines around it, what is wrong, what to write.
pub(super) fn source_card(t: &Tokens, c: &ConfigError) -> gpui::Div {
    let name = std::path::Path::new(&c.file)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "doze.hcl".into());
    let line = div()
        .font_weight(ty::REGULAR)
        .child(s(&format!("· line {}", c.line)));
    let title = div()
        .flex()
        .gap(px(6.))
        .text_size(px(ty::SM))
        .font_weight(ty::SEMIBOLD)
        .text_color(t.dim)
        .child(s(&name))
        .when(c.line > 0, |d| d.child(line));
    let summary = div()
        .font_weight(ty::SEMIBOLD)
        .text_color(t.bright)
        .child(s(&c.summary));
    let detail = div().text_color(t.dim).child(s(&format!("· {}", c.detail)));
    let fix = div()
        .flex()
        .gap(px(6.))
        .child(div().text_color(t.dim).child("To fix it"))
        .child(s(&c.hint));
    let lint = div()
        .flex()
        .gap(px(4.))
        .text_size(px(ty::SM))
        .text_color(t.dim)
        .child("The same message as")
        .child(kbd_plain("doze lint", ty::SM, t.dim, ty::REGULAR))
        .child(".");
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .mx(px(28.))
        .my(px(14.))
        .px(px(16.))
        .py(px(14.))
        .rounded(px(10.))
        .border_1()
        .border_color(t.line)
        .bg(t.panel)
        .shadow(t.lift())
        .child(title)
        .when(!c.excerpt.is_empty(), |d| d.child(excerpt(t, c)))
        .child(
            div()
                .flex()
                .gap(px(6.))
                .child(summary)
                .when(!c.detail.is_empty(), |d| d.child(detail)),
        )
        .when(!c.hint.is_empty(), |d| d.child(fix))
        .child(lint)
}

/// The lines around the mistake, the bad one marked.
fn excerpt(t: &Tokens, c: &ConfigError) -> impl IntoElement {
    let lines = c.excerpt.iter().map(|l| {
        let text = s(if l.text.is_empty() { " " } else { &l.text });
        div()
            .flex()
            .gap(px(12.))
            .when(l.bad, |d| d.bg(mix(t.bad, t.well, 18.)))
            .child(
                mono(s(&l.n.to_string()), ty::SM, t.dim)
                    .w(px(24.))
                    .flex_none(),
            )
            .child(mono(text, ty::SM, if l.bad { t.bright } else { t.text }))
    });
    div()
        .flex()
        .flex_col()
        .px(px(10.))
        .py(px(8.))
        .rounded(px(7.))
        .bg(t.well)
        .children(lines)
}

/// The strip of a stopped stack whose doze.hcl does not load: what is wrong, and Edit doze.hcl.
fn problem_strip(t: &Tokens, row: gpui::Div, problem: &str) -> gpui::Div {
    let v = div()
        .flex()
        .items_baseline()
        .child(
            div()
                .text_size(px(ty::FIGURE))
                .line_height(px(ty::LH_26))
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bad)
                .child("doze.hcl has a mistake"),
        )
        .child(
            div()
                .ml(px(6.))
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .child("nothing can start until it is fixed"),
        );
    row.child(
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .flex_1()
            .min_w_0()
            .child(v)
            .child(under(t, problem)),
    )
    .child(btn(
        t,
        "edit-hcl",
        "Edit doze.hcl",
        "⌘E",
        Btn::Primary,
        None,
    ))
}
