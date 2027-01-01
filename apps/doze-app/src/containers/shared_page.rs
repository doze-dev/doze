//! A shared container's page: the containers by group at its left with the way back, then its head, its tabs, and on
//! the Overview who uses it, why it stands as it does, how to connect, and what it takes for every stack together.
//! Every word is `doze_desk::shared::page`'s; the acts are `super::shared`'s.

use doze_desk::containers::ListGroup;
use doze_desk::overview::Row;
use doze_desk::page::parts::Kv;
use doze_desk::pulse::Recent;
use doze_desk::shared::{Connect, SharedAct, SharedPage, UserRow, Why};
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px};

use super::row_menu::Pop;
use super::shared::SharedShown;
use super::{ContainersEvent, ContainersView, PageTab, parts};
use crate::instance::ui::{card, copy_link, heading, pill};
use crate::kit::{Btn, btn_led, chip_of, mono, s, tone};
use crate::library::menu::{Entry, entry, more, pop};
use crate::overview::tiles::{row_dot, word_tone};
use crate::theme::{Tokens, ty};
use crate::widgets::{dot, small_heading};

/// Its tabs: files, a shell and Inspect are the engine's own page's, for a container that is one stack's.
const TABS: [PageTab; 3] = [PageTab::Overview, PageTab::Activity, PageTab::Logs];

/// In a window narrower than this the figures stand under the cards, not beside them, and so does the line on how it
/// stands under its name.
const BESIDE: f32 = 1040.;

/// The containers by group, this one marked, and the way back to the list.
pub(super) fn side(
    t: &Tokens,
    v: &ContainersView,
    x: &SharedShown,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let back = div()
        .id("ct-side-back")
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .h(px(30.))
        .px(px(8.))
        .mb(px(6.))
        .rounded(px(7.))
        .cursor_pointer()
        .text_color(t.text)
        .hover(|d| d.bg(t.sel))
        .on_click(cx.listener(|v, _, window, cx| v.back_to_list(None, window, cx)))
        .child("‹")
        .child("Containers");
    let groups: Vec<AnyElement> = x
        .side
        .iter()
        .map(|g| side_group(t, g, &x.page.key, cx))
        .collect();
    div()
        .w(px(crate::widgets::SIDE_W))
        .flex_none()
        .flex()
        .flex_col()
        .px(px(8.))
        .py(px(10.))
        .bg(t.side)
        .border_r_1()
        .border_color(t.line)
        .child(back)
        .child(
            div()
                .id("ct-side-list")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap(px(14.))
                .overflow_y_scroll()
                .children(groups),
        )
        .child(div().h(px(1.)).mx(px(8.)).my(px(6.)).bg(t.line))
        .child(super::corner::corner(
            t,
            &v.vitals,
            v.state.is_last_word(),
            cx,
        ))
}

fn side_group(
    t: &Tokens,
    g: &ListGroup,
    open: &str,
    cx: &mut Context<ContainersView>,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(2.))
        .child(div().mx(px(8.)).mb(px(4.)).child(small_heading(
            &g.title,
            ty::XS,
            ty::SEMIBOLD,
            t.dim,
        )))
        .children(g.rows.iter().map(|r| side_row(t, r, r.opens() == open, cx)))
        .into_any_element()
}

fn side_row(t: &Tokens, r: &Row, on: bool, cx: &mut Context<ContainersView>) -> AnyElement {
    let opens = r.opens().to_owned();
    let right = if r.awake && !r.mem.is_empty() {
        s(&r.mem)
    } else {
        s(r.look.word)
    };
    div()
        .id(SharedString::from(format!("ct-side-{opens}")))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .h(px(30.))
        .px(px(8.))
        .rounded(px(7.))
        .whitespace_nowrap()
        .cursor_pointer()
        .when(on, |d| d.bg(t.sel))
        .hover(|d| d.bg(t.sel))
        .on_click(cx.listener(move |v, _, _, cx| v.open(&opens, PageTab::Overview, cx)))
        .child(row_dot(t, r))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .text_color(if on { t.bright } else { t.text })
                .when(on, |d| d.font_weight(ty::SEMIBOLD))
                .child(s(&r.name)),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(ty::XS_UP))
                .text_color(t.dim)
                .font_features(ty::tabular())
                .child(right),
        )
        .into_any_element()
}

/// The key an act of the head has.
fn key_of(a: SharedAct) -> String {
    match a {
        SharedAct::Sleep => chip_of("Sleep now"),
        SharedAct::Restart => chip_of("Restart it"),
        _ => String::new(),
    }
}

fn verb(t: &Tokens, key: &str, act: SharedAct, cx: &mut Context<ContainersView>) -> AnyElement {
    let id: &'static str = match act {
        SharedAct::Sleep => "ct-shared-sleep",
        SharedAct::Wake => "ct-shared-wake",
        SharedAct::Start => "ct-shared-start",
        SharedAct::Restart => "ct-shared-restart",
        SharedAct::Off => "ct-shared-off",
        SharedAct::On => "ct-shared-on",
        SharedAct::Reset => "ct-shared-reset",
        SharedAct::Delete => "ct-shared-delete",
    };
    let lead = (act == SharedAct::Sleep)
        .then(|| crate::widgets::icon("icons/moon.svg", 13., t.dim).into_any_element());
    let kind = if matches!(act, SharedAct::Wake | SharedAct::Start | SharedAct::On) {
        Btn::Primary
    } else {
        Btn::Plain
    };
    let key = key.to_owned();
    btn_led(t, id, (lead, act.label()), &key_of(act), kind, None)
        .debug_selector(move || id.to_owned())
        .on_click(cx.listener(move |v, _, _, cx| v.shared_press(&key, act, cx)))
        .into_any_element()
}

/// What an entry of the ⋯ says under its name.
fn sub_of(a: SharedAct) -> &'static str {
    match a {
        SharedAct::Sleep => "until the next connection",
        SharedAct::Wake => "now, for whoever connects",
        SharedAct::Start => "for every stack that uses it",
        SharedAct::Restart => "back in a few seconds; its data stays",
        SharedAct::Off => "nothing wakes it until it is turned on",
        SharedAct::On => "a connection wakes it again",
        SharedAct::Reset => "deletes everything in it, for every stack",
        SharedAct::Delete => "the container and everything in it",
    }
}

/// The entries of `acts` on the shared container `key`.
pub(super) fn entries(
    t: &Tokens,
    key: &str,
    acts: &[SharedAct],
    cx: &mut Context<ContainersView>,
) -> Vec<AnyElement> {
    acts.iter()
        .enumerate()
        .map(|(i, act)| {
            let (act, on, chip) = (*act, key.to_owned(), key_of(*act));
            let e = Entry {
                title: act.label(),
                sub: sub_of(act),
                key: &chip,
                on: true,
                mono: false,
            };
            entry(
                t,
                ("ct-shared-menu", i),
                &e,
                cx,
                move |v: &mut ContainersView, cx| {
                    v.menu = None;
                    v.shared_press(&on, act, cx);
                    cx.notify();
                },
            )
        })
        .collect()
}

/// The head's ⋯: what is seldom done.
fn dots(
    t: &Tokens,
    v: &ContainersView,
    p: &SharedPage,
    cx: &mut Context<ContainersView>,
) -> Option<AnyElement> {
    if p.menu.is_empty() {
        return None;
    }
    let it = (format!("page:{}", p.key), Pop::Menu);
    let open = v.menu.as_ref() == Some(&it);
    let button = more(
        t,
        "ct-shared-dots",
        open,
        move |v: &mut ContainersView, cx| {
            v.menu = (v.menu.as_ref() != Some(&it)).then(|| it.clone());
            cx.notify();
        },
        cx,
    );
    let menu = open.then(|| {
        let els = entries(t, &p.key, &p.menu, cx);
        pop(
            t,
            ("ct-shared-pop", 300.),
            34.,
            els,
            |v: &mut ContainersView, cx| {
                if v.menu.take().is_some() {
                    cx.notify();
                }
            },
            cx,
        )
    });
    Some(
        div()
            .relative()
            .flex_none()
            .child(button)
            .children(menu)
            .into_any_element(),
    )
}

/// How it stands and who uses it: the state word in its tone, as on every surface, and the rest of the line quiet.
fn lead(t: &Tokens, p: &SharedPage) -> gpui::Div {
    let row = Row {
        look: p.look,
        kind: "container".to_owned(),
        ..Row::default()
    };
    let (before, after) = p
        .lead
        .split_once(p.look.word)
        .unwrap_or((p.lead.as_str(), ""));
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_color(t.dim)
        .child(s(before))
        .when(!after.is_empty(), |d| {
            d.child(div().text_color(word_tone(t, &row)).child(s(p.look.word)))
        })
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .child(s(after)),
        )
}

/// The dot, its name, how it stands and who uses it, and its acts.
fn head(
    t: &Tokens,
    v: &ContainersView,
    p: &SharedPage,
    beside: bool,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let mark =
        crate::instance::ui::state_mark(t, doze_display::Look::of_word(p.look.word), false, 10.);
    let mut right: Vec<AnyElement> = Vec::new();
    match v.shared_doing(&p.key) {
        Some(d) => {
            let spin = crate::widgets::spinner("ct-shared-spin", 12., t.cool);
            right.push(
                btn_led(
                    t,
                    "ct-shared-doing",
                    (Some(spin), d.word()),
                    "",
                    Btn::Quiet,
                    None,
                )
                .cursor_default()
                .into_any_element(),
            );
        }
        None => {
            right.extend(p.verbs.iter().map(|a| verb(t, &p.key, *a, cx)));
            right.extend(dots(t, v, p, cx));
        }
    }
    let row = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(12.))
        .child(mark)
        .child(
            div()
                .flex_none()
                .max_w(px(420.))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .text_size(px(ty::XL))
                .font_weight(ty::HEADING)
                .text_color(t.bright)
                .child(s(&p.name)),
        )
        .child(
            div()
                .flex_none()
                .max_w(px(220.))
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(mono(s(&p.image), ty::SM, t.dim)),
        )
        .child(if beside { lead(t, p) } else { div().flex_1() })
        .children(right);
    if beside {
        return row;
    }
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(6.))
        .child(row)
        // In line with the name: past the dot and the gap after it.
        .child(div().flex().pl(px(22.)).child(lead(t, p)))
}

/// One stack that uses it: its dot, name, folder, and the way to it.
fn user(t: &Tokens, (i, u): (usize, &UserRow), cx: &mut Context<ContainersView>) -> gpui::Div {
    let mark = dot(if u.running { t.good } else { t.dim });
    let open = u.open.clone().map(|key| {
        copy_link(t, ("ct-user-open", i), "Open stack").on_click(cx.listener(move |_, _, _, cx| {
            cx.emit(ContainersEvent::Stack(key.clone()));
        }))
    });
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(44.))
        .border_t_1()
        .border_color(t.line)
        .child(mark)
        .child(
            div()
                .w(px(110.))
                .flex_none()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bright)
                .child(s(&u.stack)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .whitespace_nowrap()
                .child(div().overflow_hidden().text_ellipsis().child(mono(
                    s(&u.folder),
                    ty::SM,
                    t.dim,
                )))
                .when(!u.at.is_empty(), |d| {
                    let at = mono(s(&u.at), ty::SM, t.text);
                    d.py(px(8.))
                        .child(div().overflow_hidden().text_ellipsis().child(at))
                })
                .when(!u.note.is_empty(), |d| {
                    d.py(px(8.)).child(div().text_color(t.warn).child(u.note))
                }),
        )
        // As wide in every row, whatever it says, so the columns stay in line.
        .child(
            div()
                .w(px(80.))
                .flex_none()
                .flex()
                .justify_end()
                .children(open.map(|a| a.flex_none())),
        )
}

fn used_by(t: &Tokens, p: &SharedPage, cx: &mut Context<ContainersView>) -> gpui::Div {
    if p.used.is_empty() {
        let mut c = card(t).child(heading(t, "Used by", None)).child(
            div()
                .text_color(t.dim)
                .child("No stack uses it. It stays, with its data, until you delete it."),
        );
        if p.menu.contains(&SharedAct::Delete) {
            c = c.child(delete(t, p, cx));
        }
        return c;
    }
    let mut c = card(t).child(heading(t, "Used by", Some(p.used_sub)));
    for u in p.used.iter().enumerate() {
        c = c.child(user(t, u, cx));
    }
    if p.menu.contains(&SharedAct::Delete) {
        c = c.child(delete(t, p, cx));
    }
    c
}

/// Its Delete…, under who uses it.
fn delete(t: &Tokens, p: &SharedPage, cx: &mut Context<ContainersView>) -> gpui::Div {
    let key = p.key.clone();
    let link = copy_link(t, "ct-unused-delete", SharedAct::Delete.label())
        .text_color(t.bad)
        .on_click(cx.listener(move |v, _, _, cx| {
            v.shared_press(&key, SharedAct::Delete, cx);
        }));
    div().flex().child(link)
}

fn why(t: &Tokens, w: &Why, look: gpui::Hsla) -> gpui::Div {
    let mut c = card(t).child(heading(t, &w.title, None));
    if !w.pill.is_empty() {
        c = c.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .child(pill(t, look, s(&w.pill)))
                .child(div().text_color(t.dim).child(w.beside)),
        );
    }
    c.child(div().text_color(t.dim).child(s(&w.then)))
}

fn connect(t: &Tokens, c: &Connect, cx: &mut Context<ContainersView>) -> gpui::Div {
    let row = |k: &str, v: &str, copy: bool| Kv {
        k: k.to_owned(),
        v: v.to_owned(),
        copy: if copy { v.to_owned() } else { String::new() },
        mono: copy,
        ..Kv::default()
    };
    let mut rows = Vec::new();
    if !c.address.is_empty() {
        rows.push(row("Address", &c.address, true));
    }
    rows.push(row("Data", c.data, false));
    parts::facts(t, "Connect", &rows, cx)
}

/// A figure and what it is of.
fn figure(t: &Tokens, title: &str, (value, of): &(String, &'static str)) -> gpui::Div {
    card(t).flex_1().child(heading(t, title, None)).child(
        div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap(px(6.))
            .child(
                div()
                    .flex_none()
                    .text_size(px(ty::FIGURE))
                    .line_height(px(ty::LH_26))
                    .font_weight(ty::SEMIBOLD)
                    .font_features(ty::tabular())
                    .text_color(t.bright)
                    .child(s(value)),
            )
            .child(div().text_color(t.dim).child(*of)),
    )
}

fn overview(
    t: &Tokens,
    p: &SharedPage,
    beside: bool,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let main = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(14.))
        .child(used_by(t, p, cx))
        .child(why(t, &p.why, tone(t, p.look.tone)))
        .child(connect(t, &p.connect, cx));
    let figures = [
        figure(t, "Memory", &p.memory),
        figure(t, "Connections", &p.conns),
    ];
    if beside {
        let col = div().flex().flex_col().w(px(270.)).flex_none().gap(px(14.));
        // Each as tall as what it says, not stretched down the page.
        let col = col.children(figures.map(|f| f.flex_none()));
        div()
            .flex()
            .items_start()
            .gap(px(14.))
            .child(main)
            .child(col)
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(div().flex().gap(px(14.)).children(figures))
            .child(main)
    }
}

/// What happened to it, newest first, in Home's Recent's own rows.
fn activity(t: &Tokens, rows: &[Recent], quiet: &'static str) -> gpui::Div {
    let mut c = card(t).child(heading(
        t,
        "Activity",
        Some("its wakes and sleeps, for every stack"),
    ));
    if rows.is_empty() {
        return c.child(div().text_color(t.dim).child(quiet));
    }
    for r in rows {
        c = c.child(crate::library::recent::line(t, r));
    }
    c
}

/// The page.
pub(super) fn page(
    t: &Tokens,
    v: &ContainersView,
    x: &SharedShown,
    width: f32,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let body = match v.tab {
        PageTab::Logs => super::logs::tab(t, v, &x.page.key, cx),
        PageTab::Activity => activity(t, &x.activity, x.page.quiet),
        _ => overview(t, &x.page, width >= BESIDE, cx),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .when(v.tab == PageTab::Logs, |d| d.flex_1().min_h_0())
        .child(head(t, v, &x.page, width >= BESIDE, cx))
        .child(super::page::tab_strip(t, &TABS, v.tab, cx))
        .child(body)
}
