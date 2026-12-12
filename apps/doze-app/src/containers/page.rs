//! Storyboard app-07: one container's page in a service page's skeleton: the way back (Containers › its group › it),
//! the head (name, state, the verbs the engine has), its line, the tabs, then the tab (the Overview is
//! `overview`'s). The Shell tab is the commands to copy: the app has no terminal, and nothing here pretends to be one.

use doze_containers_view::page::Verb;
use doze_desk::containers::{Ask, ContainerPage};
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px};

use super::{ContainersView, PageTab};
use crate::instance::ui::{card, copy_link, heading, pill};
use crate::kit::{Btn, btn_led, chip_of, dot_tone, flip_copied, mono, s, says_copied};
use crate::theme::{Tokens, ty};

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
            Verb::Remove => c.ask_remove(&name, cx),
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
        PageTab::Overview => div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .children(super::why::panel(t, v, &name, cx))
            .child(super::overview::overview(t, v, p, cx)),
        PageTab::Logs => super::logs::tab(t, v, &name, cx),
        PageTab::Files => super::files::tab(t, v, cx),
        PageTab::Shell => shell(t, p, cx),
        PageTab::Inspect => inspect(t, v, &name),
    };
    // On Logs and Files the page fills the height and keeps its head; the tab's card takes what is left.
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .when(matches!(v.tab, PageTab::Logs | PageTab::Files), |d| {
            d.flex_1().min_h_0()
        })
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
