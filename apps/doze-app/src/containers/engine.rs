//! Storyboard app-09: the engine's own figures. Its state and last wake; Memory; Staying warm (read-only: the
//! engine has no operation to set its window yet); Disk; Docker (what `doze containers doctor` says of it, and
//! the two ways to point docker here); its version, and the checks and its log through the commands' library.

use doze_containers_view::engine::{StopVerb, stop_ask};
use doze_desk::containers::tools::Tool;
use doze_desk::containers::{Ask, EnginePage};
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::{Confirm, ContainersView, parts};
use crate::instance::ui::{button, card, heading, pill};
use crate::kit::{dot_tone, flip_copied, mono, s, says_copied};
use crate::theme::{Tokens, ty};

fn kv(t: &Tokens, k: &str, v: &str) -> gpui::Div {
    div()
        .flex()
        .gap(px(12.))
        .min_h(px(24.))
        .child(div().w(px(130.)).flex_none().text_color(t.dim).child(s(k)))
        .child(div().flex_1().min_w_0().text_color(t.bright).child(s(v)))
}

fn memory(t: &Tokens, p: &EnginePage) -> gpui::Div {
    let m = &p.memory;
    let mut c = card(t).child(heading(t, "Memory", None)).child(
        div()
            .flex()
            .items_baseline()
            .gap(px(8.))
            .child(mono(m.now.clone(), ty::FIGURE, t.bright))
            .child(div().text_color(t.dim).child(s(&m.while_what))),
    );
    if let Some(w) = &m.warm {
        c = c.child(kv(t, "Empty and warm", w));
    }
    if let Some(a) = &m.asleep {
        c = c.child(kv(t, "Asleep", a));
    }
    c
}

fn warm(t: &Tokens, p: &EnginePage) -> gpui::Div {
    let w = &p.warm;
    let mut c = card(t).child(heading(t, "Staying warm", None)).child(
        div()
            .text_size(px(ty::SM_UP))
            .line_height(px(ty::LH_18))
            .child(s(&w.sentence)),
    );
    if let Some(window) = &w.window {
        c = c.child(kv(t, "Window", window));
    }
    if let Some(cost) = &w.cost {
        c = c.child(div().text_size(px(ty::SM)).text_color(t.dim).child(s(cost)));
    }
    c
}

fn disk(t: &Tokens, p: &EnginePage) -> gpui::Div {
    // A plain share is a category, never a status: the categorical ramp, so no part reads as a warning. The engine
    // does not say its disk's capacity, so this is what it holds, not how full the disk is.
    let colours = [t.cat(0), t.cat(1), t.cat(3)];
    let bar = div()
        .flex()
        .h(px(8.))
        .rounded(px(4.))
        .overflow_hidden()
        .bg(t.track)
        .children(
            p.disk
                .iter()
                .zip(colours)
                .map(|(d, c)| div().h_full().w(gpui::relative(d.share as f32)).bg(c)),
        );
    let mut c = card(t).child(heading(t, "Disk", None));
    if p.disk.is_empty() {
        return c.child(div().text_color(t.dim).child("Not said yet."));
    }
    c = c.child(bar);
    for (d, colour) in p.disk.iter().zip(colours) {
        c = c.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().size(px(8.)).rounded(px(2.)).bg(colour))
                .child(kv(t, d.name, &d.size).flex_1()),
        );
    }
    c
}

fn docker(t: &Tokens, v: &ContainersView, cx: &mut Context<ContainersView>) -> gpui::Div {
    let mut c = card(t).child(heading(t, "Docker", None));
    let Some(d) = &v.docker else {
        return c.child(div().text_color(t.dim).child("looking…"));
    };
    for r in &d.rows {
        c = c.child(kv(t, &r.k, &r.v));
        if !r.note.is_empty() {
            c = c.child(
                div()
                    .pl(px(142.))
                    .mt(px(-4.))
                    .text_size(px(ty::XS))
                    .text_color(t.dim)
                    .child(s(&r.note)),
            );
        }
    }
    let mut buttons = div().flex().gap(px(8.)).mt(px(4.));
    if d.offer_default {
        buttons = buttons.child(
            button(t, "ct-default", "Make Doze the default Docker…", "", false).on_click(
                cx.listener(|v, _, _, cx| v.say("the default-Docker sheet is not built yet", cx)),
            ),
        );
    }
    let copied = says_copied("ct-shell-line", cx);
    let line = d.shell_line.clone();
    buttons = buttons.child(
        button(
            t,
            "ct-shell-line",
            if copied {
                "Copied"
            } else {
                "Copy the shell line"
            },
            "",
            false,
        )
        .on_click(cx.listener(move |_, _, _, cx| {
            crate::outward::copy(cx, &line);
            flip_copied("ct-shell-line", cx);
        })),
    );
    c.child(buttons)
}

fn tools(
    t: &Tokens,
    v: &ContainersView,
    p: &EnginePage,
    cx: &mut Context<ContainersView>,
) -> Vec<AnyElement> {
    let label = |tool: Tool, idle: &'static str| {
        if v.running == Some(tool) {
            "running…"
        } else {
            idle
        }
    };
    let foot = card(t)
        .flex_row()
        .items_center()
        .gap(px(12.))
        .child(div().flex_1().child(s(&p.version)))
        .child(
            button(
                t,
                "ct-checks",
                label(Tool::Checks, "Run the checks"),
                "",
                false,
            )
            .on_click(cx.listener(|v, _, _, cx| v.run_tool(Tool::Checks, cx))),
        )
        .child(
            button(
                t,
                "ct-engine-log",
                label(Tool::EngineLog, "Engine log"),
                "",
                false,
            )
            .on_click(cx.listener(|v, _, _, cx| v.run_tool(Tool::EngineLog, cx))),
        );
    let mut out = vec![foot.into_any_element()];
    if let Some(said) = &v.said {
        let close = cx.listener(|v, _, _, cx| {
            v.said = None;
            cx.notify();
        });
        out.push(
            card(t)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(div().flex_1().child(heading(t, said.tool.title(), None)))
                        .child(button(t, "ct-said-close", "Close", "", false).on_click(close)),
                )
                .child(div().flex().flex_col().children(said.text.lines().map(|l| {
                    mono(l.to_owned(), ty::SM, if said.ok { t.text } else { t.bad })
                        .into_any_element()
                })))
                .into_any_element(),
        );
    }
    out
}

fn asking(t: &Tokens, v: &ContainersView, cx: &mut Context<ContainersView>) -> gpui::Div {
    let awake: Vec<String> = v
        .state
        .containers
        .iter()
        .filter(|c| doze_containers_view::container::is_awake(c))
        .map(|c| c.name.clone())
        .collect();
    let (lines, _) = stop_ask(StopVerb::Sleep, &awake);
    card(t)
        .child(
            div()
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bright)
                .child("Sleep the engine?"),
        )
        .children(
            lines
                .iter()
                .map(|l| div().text_size(px(ty::SM_UP)).child(s(&l.plain()))),
        )
        .child(
            div()
                .flex()
                .gap(px(8.))
                .child(
                    button(t, "ct-sleep-no", "Cancel", "", false).on_click(cx.listener(
                        |v, _, _, cx| {
                            v.confirm = None;
                            cx.notify();
                        },
                    )),
                )
                .child(
                    button(t, "ct-sleep-yes", "Stop them and sleep", "", true)
                        .on_click(cx.listener(|v, _, _, cx| v.ask(Ask::SleepEngine, "", true, cx))),
                ),
        )
}

/// The page; nothing but a line when no engine has answered.
pub(super) fn page(
    t: &Tokens,
    v: &ContainersView,
    p: Option<&EnginePage>,
    cx: &mut Context<ContainersView>,
) -> impl IntoElement {
    let Some(p) = p else {
        return div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(parts::head(t, "Engine", "", Vec::new()))
            .child(
                div()
                    .text_color(t.dim)
                    .child("No containers engine answers on this Mac."),
            );
    };
    let mut right: Vec<AnyElement> = Vec::new();
    if let Some(word) = p.verb {
        right.push(
            button(t, "ct-engine-verb", word, "", false)
                .on_click(cx.listener(move |v, _, _, cx| match word {
                    "Sleep now…" => {
                        v.confirm = Some(Confirm::Sleep);
                        cx.notify();
                    }
                    "Sleep now" => v.ask(Ask::SleepEngine, "", false, cx),
                    _ => v.ask(Ask::WakeEngine, "", false, cx),
                }))
                .into_any_element(),
        );
    }
    let head = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .text_size(px(ty::XL))
                .font_weight(ty::HEADING)
                .text_color(t.bright)
                .child("Engine"),
        )
        .child(pill(t, dot_tone(t, p.pill.dot), s(&p.pill.text)))
        .child(div().min_w_0().text_color(t.dim).child(s(&p.detail)))
        .child(div().flex_1())
        .children(right);
    let row = |a: gpui::Div, b: gpui::Div| {
        div()
            .flex()
            .gap(px(14.))
            .child(a.flex_1())
            .child(b.flex_1())
    };
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(head)
        .children((v.confirm == Some(Confirm::Sleep)).then(|| asking(t, v, cx)))
        .child(row(memory(t, p), warm(t, p)))
        .child(row(disk(t, p), docker(t, v, cx)))
        .children(tools(t, v, p, cx))
}
