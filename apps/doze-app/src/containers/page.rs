//! Storyboard app-07: one container's page in a service page's skeleton: the way back (Containers › its group › it),
//! the head (name, state, the verbs the engine has), its line, the tabs, then Reach it, the state card, Vitals and
//! What it said. The Shell tab is the commands to copy: the app has no terminal, and nothing here pretends to be one.

use doze_containers_view::page::Verb;
use doze_desk::containers::{Ask, ContainerPage};
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px};

use super::{ContainersView, PageTab, parts};
use crate::instance::ui::{card, copy_link, heading, pill};
use crate::kit::{Btn, btn_led, chip_of, dot_tone, flip_copied, mono, s, says_copied};
use crate::theme::{Tokens, ty};

const SAID_LINES: usize = 3;

/// One of the head's buttons. Wake is the primary one of a sleeping container; Sleep now carries the moon the stacks'
/// Sleep has, and its key.
fn verb(t: &Tokens, v: Verb, name: &str, cx: &mut Context<ContainersView>) -> AnyElement {
    let id: &'static str = match v {
        Verb::Wake => "ct-wake",
        Verb::Start => "ct-start",
        Verb::Sleep => "ct-sleep",
        Verb::Stop => "ct-stop",
        Verb::Remove => "ct-remove",
        Verb::TurnOff => "ct-turn-off",
        Verb::TurnOn => "ct-turn-on",
    };
    let (lead, key) = match v {
        Verb::Sleep => (
            Some(crate::widgets::icon("icons/moon.svg", 13., t.dim).into_any_element()),
            chip_of("Sleep now"),
        ),
        _ => (None, String::new()),
    };
    let kind = if matches!(v, Verb::Wake | Verb::TurnOn) {
        Btn::Primary
    } else {
        Btn::Plain
    };
    let name = name.to_owned();
    btn_led(t, id, (lead, v.label()), &key, kind, None)
        .debug_selector(move || id.to_owned())
        .on_click(cx.listener(move |c, _, _, cx| match v {
            // A stack's Turn on and Turn off: its stack's daemon is asked (`routed`), never the engine.
            Verb::Wake | Verb::Start | Verb::TurnOn => c.ask(Ask::Start, &name, false, cx),
            Verb::Sleep => c.ask(Ask::Sleep, &name, false, cx),
            Verb::Stop | Verb::TurnOff => c.ask(Ask::Stop, &name, false, cx),
            Verb::Remove => c.remove_later(vec![name.clone()], cx),
        }))
        .into_any_element()
}

/// The way back: `Containers › its group › it`. Containers is the whole list; the group is the list filtered to it
/// (the list's own Filter, typed for the person), the container still selected.
fn crumbs(t: &Tokens, p: &ContainerPage, cx: &mut Context<ContainersView>) -> gpui::Div {
    let link = |label: SharedString, id: &'static str| {
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .text_color(t.text)
            .cursor_pointer()
            .hover(|s| s.text_color(t.accent))
            .child(label)
    };
    let sep = || div().text_color(t.dim).child("›");
    let group = p.group.clone();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(7.))
        .text_size(px(ty::SM))
        .whitespace_nowrap()
        .child(
            link("Containers".into(), "ct-crumb-list")
                .on_click(cx.listener(|c, _, window, cx| c.back_to_list(None, window, cx))),
        )
        .child(sep())
        .child(link(s(&p.group), "ct-crumb-group").on_click(cx.listener(
            move |c, _, window, cx| {
                c.back_to_list(Some(&group), window, cx);
            },
        )))
        .child(sep())
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .text_color(t.bright)
                .font_weight(ty::MEDIUM)
                .child(s(&p.page.name)),
        )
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
            reach(t, p, cx),
            parts::facts(t, "Vitals", &p.vitals, cx).children(live(t, v)),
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
        PageTab::Logs => super::logs::tab(t, v, &name, cx),
        PageTab::Shell => shell(t, p, cx),
        PageTab::Inspect => inspect(t, v, &name),
    };
    // On Logs the page fills the height and keeps its head; the tab's card takes what is left.
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .when(v.tab == PageTab::Logs, |d| d.flex_1().min_h_0())
        .child(crumbs(t, p, cx))
        .child(head.flex_none())
        .child(
            mono(p.page.sub.clone(), ty::SM, t.dim)
                .mt(px(-8.))
                .flex_none(),
        )
        .child(tabs(t, v.tab, cx))
        .child(body)
}

/// The live tiles (memory, CPU, processes) with their peaks, from the meters sampled while the window shows.
fn live(t: &Tokens, v: &ContainersView) -> Option<gpui::Div> {
    if v.live.is_empty() {
        return None;
    }
    Some(
        div()
            .flex()
            .gap(px(10.))
            .mt(px(4.))
            .children(v.live.iter().map(|tile| {
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .gap(px(2.))
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .bg(t.well)
                    .child(div().text_size(px(ty::XS)).text_color(t.dim).child(tile.k))
                    .child(mono(tile.now.clone(), ty::MD, t.bright))
                    .child(
                        div()
                            .text_size(px(ty::XS))
                            .text_color(t.dim)
                            .child(s(&tile.peak)),
                    )
            })),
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
