//! Storyboard app-07: one container's page in a service page's skeleton: the head (name, state, the verbs the
//! engine has), its line, the tabs, then Reach it, the state card, Vitals and What it said. The Shell tab is the
//! commands to copy: the app has no terminal, and nothing here pretends to be one.

use doze_containers_view::page::Verb;
use doze_desk::containers::{Ask, ContainerPage};
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px};

use super::{Confirm, ContainersView, PageTab, parts};
use crate::instance::ui::{button, card, copy_link, heading, pill};
use crate::kit::{dot_tone, flip_copied, mono, s, says_copied};
use crate::theme::{Tokens, ty};

const SAID_LINES: usize = 3;

fn verb(t: &Tokens, v: Verb, name: &str, cx: &mut Context<ContainersView>) -> AnyElement {
    let id: &'static str = match v {
        Verb::Wake => "ct-wake",
        Verb::Start => "ct-start",
        Verb::Stop => "ct-stop",
        Verb::Remove => "ct-remove",
    };
    let name = name.to_owned();
    button(t, id, v.label(), "", false)
        .on_click(cx.listener(move |c, _, _, cx| match v {
            Verb::Wake | Verb::Start => c.ask(Ask::Start, &name, false, cx),
            Verb::Stop => c.ask(Ask::Stop, &name, false, cx),
            Verb::Remove => {
                c.confirm = Some(Confirm::Remove(name.clone()));
                cx.notify();
            }
        }))
        .into_any_element()
}

fn tabs(t: &Tokens, on: PageTab, cx: &mut Context<ContainersView>) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .gap(px(4.))
        .border_b_1()
        .border_color(t.line)
        .children(PageTab::ALL.into_iter().map(|tab| {
            let lit = tab == on;
            div()
                .id(SharedString::from(format!("ct-tab-{}", tab.title())))
                .px(px(12.))
                .pt(px(9.))
                .pb(px(8.))
                .mb(px(-1.))
                .border_b_2()
                .border_color(if lit {
                    t.accent
                } else {
                    gpui::transparent_black()
                })
                .text_color(if lit { t.bright } else { t.dim })
                .cursor_pointer()
                .hover(|s| s.text_color(t.text))
                .on_click(cx.listener(move |v, _, _, cx| v.set_tab(tab, cx)))
                .child(tab.title())
        }))
}

/// What it said: the last lines of its kept log, or why they could not be read.
fn log_lines(t: &Tokens, v: &ContainersView, name: &str, last: Option<usize>) -> gpui::Div {
    let body = match &v.log {
        Some((who, Ok(lines))) if who == name => {
            let from = last.map_or(0, |n| lines.len().saturating_sub(n));
            let shown: Vec<&String> = lines.iter().skip(from).collect();
            if shown.is_empty() {
                return div().text_color(t.dim).child("Nothing written yet.");
            }
            shown
                .into_iter()
                .map(|l| mono(l.clone(), ty::SM, t.dim).into_any_element())
                .collect::<Vec<_>>()
        }
        Some((who, Err(why))) if who == name => {
            vec![div().text_color(t.dim).child(s(why)).into_any_element()]
        }
        _ => vec![div().text_color(t.dim).child("reading…").into_any_element()],
    };
    div().flex().flex_col().gap(px(4.)).children(body)
}

fn overview(
    t: &Tokens,
    v: &ContainersView,
    p: &ContainerPage,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let state = parts::facts_after(t, &p.page.card, Some(&p.page.sentence), &p.sleep, cx);
    let said = card(t)
        .child(heading(t, "What it said", None))
        .child(log_lines(t, v, &p.page.name, Some(SAID_LINES)));
    let col = |a: gpui::Div, b: gpui::Div| {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(14.))
            .child(a)
            .child(b)
    };
    div()
        .flex()
        .gap(px(14.))
        .child(col(
            parts::facts(t, "Reach it", &p.reach, cx),
            parts::facts(t, "Vitals", &p.vitals, cx),
        ))
        .child(col(state, said))
}

fn shell(t: &Tokens, p: &ContainerPage, cx: &mut Context<ContainersView>) -> gpui::Div {
    let mut c = card(t).child(heading(
        t,
        "Shell",
        Some("in your terminal: the app has no terminal of its own"),
    ));
    for (i, cmd) in p.page.shell.iter().enumerate() {
        let id = format!("ct-shell-{i}");
        let copied = says_copied(&id, cx);
        let (line, weak) = (cmd.line.clone(), cx.entity().downgrade());
        c = c
            .child(div().text_size(px(ty::SM_UP)).child(s(&cmd.says)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(mono(cmd.line.clone(), ty::SM_UP, t.bright).flex_1())
                    .child(
                        copy_link(
                            t,
                            SharedString::from(id.clone()),
                            if copied { "Copied" } else { "Copy" },
                        )
                        .on_click(move |_, _, cx| {
                            crate::outward::copy(cx, &line);
                            let id = id.clone();
                            let _ = weak.update(cx, |_, cx| flip_copied(id, cx));
                        }),
                    ),
            );
    }
    c
}

fn inspect(t: &Tokens, v: &ContainersView, name: &str) -> gpui::Div {
    let text = v
        .state
        .containers
        .iter()
        .find(|c| c.name == name)
        .and_then(|c| serde_json::to_string_pretty(c).ok())
        .unwrap_or_default();
    card(t)
        .child(heading(
            t,
            "Inspect",
            Some("the engine's view of it, as container.inspect gives it"),
        ))
        .child(
            div().flex().flex_col().children(
                text.lines()
                    .map(|l| mono(l.to_owned(), ty::SM, t.text).into_any_element()),
            ),
        )
}

fn asking(t: &Tokens, name: &str, cx: &mut Context<ContainersView>) -> gpui::Div {
    let (yes, no) = (name.to_owned(), cx.entity().downgrade());
    card(t)
        .flex_row()
        .items_center()
        .gap(px(12.))
        .child(div().flex_1().child(s(&format!(
            "Remove {name}? The container goes; its volumes and image stay."
        ))))
        .child(
            button(t, "ct-remove-no", "Cancel", "", false).on_click(move |_, _, cx| {
                let _ = no.update(cx, |v, cx| {
                    v.confirm = None;
                    cx.notify();
                });
            }),
        )
        .child(
            button(t, "ct-remove-yes", "Remove", "", true)
                .on_click(cx.listener(move |v, _, _, cx| v.ask(Ask::Remove, &yes, true, cx))),
        )
}

/// The page.
pub(super) fn page(
    t: &Tokens,
    v: &ContainersView,
    p: &ContainerPage,
    cx: &mut Context<ContainersView>,
) -> impl IntoElement {
    let name = p.page.name.clone();
    let mut right: Vec<AnyElement> =
        vec![pill(t, dot_tone(t, p.dot), s(&p.pill)).into_any_element()];
    right.push(div().flex_1().into_any_element());
    right.extend(p.page.verbs.iter().map(|b| verb(t, *b, &name, cx)));
    let head = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .text_size(px(ty::XL))
                .font_weight(ty::HEADING)
                .text_color(t.bright)
                .child(s(&name)),
        )
        .children(right);
    let body = match v.tab {
        PageTab::Overview => overview(t, v, p, cx),
        PageTab::Logs => card(t)
            .child(heading(
                t,
                "Logs",
                Some("the log the engine keeps · reading it wakes nothing"),
            ))
            .child(log_lines(t, v, &name, None)),
        PageTab::Shell => shell(t, p, cx),
        PageTab::Inspect => inspect(t, v, &name),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .child(head)
        .child(mono(p.page.sub.clone(), ty::SM, t.dim).mt(px(-8.)))
        .children(match &v.confirm {
            Some(Confirm::Remove(n)) if *n == name => Some(asking(t, n, cx)),
            _ => None,
        })
        .child(tabs(t, v.tab, cx))
        .child(body)
}
