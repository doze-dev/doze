//! Storyboard app-06: the containers by group (Compose projects, stacks, the rest), each a stack List view's row:
//! mark, name, the state word and why, image, address, memory, switch. The switch is start and stop; a sleeping
//! container's switch stays on, because asleep is not off.

use doze_desk::containers::{Ask, ListGroup, ListPage};
use doze_desk::overview::Row;
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px};

use super::{ContainersView, PageTab, parts};
use crate::kit::{Btn, btn, s};
use crate::overview::tiles::{row_dot, word_tone};
use crate::theme::{Tokens, ty};
use crate::widgets::{Mono as _, switch};

/// The state word in its tone, and why: wide enough for the longest the view says with its figure whole
/// (`awake · woken by a connection · 702 ms`, moves-01); the image's column gives way.
fn state(t: &Tokens, r: &Row) -> gpui::Div {
    let why = if r.because.is_empty() {
        String::new()
    } else {
        format!(" · {}", r.because)
    };
    div()
        .w(px(300.))
        // It gives way in a narrow window (Home's Containers door at 900 px), so the address stays whole.
        .min_w(px(90.))
        .flex_shrink(1.)
        .flex()
        .whitespace_nowrap()
        .overflow_hidden()
        .child(
            div()
                .flex_none()
                .font_weight(ty::SEMIBOLD)
                .text_color(word_tone(t, r))
                .child(r.look.word),
        )
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .text_color(if r.trouble { t.bad } else { t.dim })
                .child(s(&why)),
        )
}

fn row(
    t: &Tokens,
    r: &Row,
    addr_w: f32,
    selected: bool,
    cx: &mut Context<ContainersView>,
) -> AnyElement {
    let (open, flip) = (r.name.clone(), r.name.clone());
    let ask = if r.on { Ask::Stop } else { Ask::Start };
    div()
        .id(SharedString::from(format!("ct-row-{}", r.name)))
        .flex()
        .items_center()
        .gap(px(14.))
        .h(px(40.))
        .px(px(16.))
        .border_t_1()
        .border_color(t.line)
        .cursor_pointer()
        .when(selected, |d| d.bg(t.sel))
        .hover(|d| d.bg(t.sel))
        .on_click(cx.listener(move |v, _, _, cx| v.open(&open, PageTab::Overview, cx)))
        .child(div().w(px(10.)).flex_none().child(row_dot(t, r)))
        .child(
            div()
                .w(px(170.))
                .min_w(px(90.))
                .flex_shrink(1.)
                .text_size(px(ty::MD))
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bright)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(s(&r.name)),
        )
        .child(state(t, r))
        .child(cell(&r.engine, None, t.dim))
        .child(cell(&r.address, Some(addr_w), t.text))
        .child(
            div()
                .w(px(70.))
                .flex_none()
                .flex()
                .justify_end()
                .text_size(px(ty::SM_UP))
                .font_features(ty::tabular())
                .text_color(t.dim)
                .child(s(&r.mem)),
        )
        .child(
            div()
                .id(SharedString::from(format!("ct-sw-{}", r.name)))
                .w(px(34.))
                .flex_none()
                .on_click(cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    v.ask(ask, &flip, false, cx);
                }))
                .child(switch(
                    t,
                    &format!("containers/{}", r.name),
                    r.on,
                    false,
                    false,
                )),
        )
        .into_any_element()
}

/// The address column, as wide as the longest address on the page so that none is cut: an address is what a person
/// copies, so the image's column gives way instead. A monospace cell's advance at its size is 0.6 em; the bounds keep
/// a page of short `localhost:` ports from squeezing the column and a freak name from taking the row.
fn address_width(p: &ListPage) -> f32 {
    let longest = p
        .groups
        .iter()
        .flat_map(|g| g.rows.iter())
        .map(|r| r.address.chars().count())
        .max()
        .unwrap_or(0);
    #[allow(clippy::cast_precision_loss)] // WHY: a character count, far under 2^24
    let w = longest as f32 * ty::SM * 0.6 + 12.;
    w.clamp(140., 360.)
}

fn cell(text: &str, w: Option<f32>, color: gpui::Hsla) -> gpui::Div {
    let d = div()
        .min_w_0()
        .mono_face()
        .text_size(px(ty::SM))
        .text_color(color)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(s(text));
    match w {
        Some(w) => d.w(px(w)).flex_none(),
        None => d.flex_1(),
    }
}

fn group(
    t: &Tokens,
    g: &ListGroup,
    addr_w: f32,
    selected: Option<&str>,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .rounded(px(10.))
        .border_1()
        .border_color(t.line)
        .bg(t.panel)
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(10.))
                .px(px(16.))
                .py(px(10.))
                .child(
                    div()
                        .text_size(px(ty::MD_UP))
                        .font_weight(ty::HEADING)
                        .text_color(t.bright)
                        .child(s(&g.title)),
                )
                .child(
                    div()
                        .text_size(px(ty::SM))
                        .text_color(t.dim)
                        .child(s(&g.sub)),
                ),
        )
        .children(
            g.rows
                .iter()
                .map(|r| row(t, r, addr_w, selected == Some(r.name.as_str()), cx)),
        )
}

/// The page.
pub(super) fn page(
    t: &Tokens,
    v: &ContainersView,
    p: &ListPage,
    filter_on: bool,
    cx: &mut Context<ContainersView>,
) -> impl IntoElement {
    let toggle = show_stopped(t, v, p, cx);
    let mut right: Vec<AnyElement> = super::keys::filter_box(t, v, filter_on)
        .filter(|_| !v.state.containers.is_empty())
        .map(IntoElement::into_any_element)
        .into_iter()
        .collect();
    page_rest(t, v, p, toggle, &mut right, cx)
}

/// Show stopped: always in its place (board app-06), so the head does not shift when something stops; quiet, and
/// asking nothing, while there is nothing stopped to show.
fn show_stopped(
    t: &Tokens,
    v: &ContainersView,
    p: &ListPage,
    cx: &mut Context<ContainersView>,
) -> gpui::Stateful<gpui::Div> {
    let label = if v.all {
        "Hide stopped"
    } else {
        "Show stopped"
    };
    let any = v.all || p.hidden > 0;
    btn(
        t,
        "ct-show-stopped",
        label,
        "",
        if any { Btn::Plain } else { Btn::Quiet },
        any.then(|| -> crate::kit::Click {
            let e = cx.entity();
            Box::new(move |_, _, cx| {
                e.update(cx, |v, cx| {
                    v.all = !v.all;
                    v.refresh(cx);
                });
            })
        }),
    )
    .when(!any, |b| b.cursor_default())
}

/// The page after its head's first parts: Clear exited and Show stopped, then the groups.
fn page_rest(
    t: &Tokens,
    v: &ContainersView,
    p: &ListPage,
    toggle: gpui::Stateful<gpui::Div>,
    right: &mut Vec<AnyElement>,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    if let Some(label) = doze_desk::containers::sheets::clear_label(&v.state) {
        let e = cx.entity();
        right.push(
            btn(
                t,
                "ct-clear-exited",
                &label,
                "",
                Btn::Plain,
                Some(Box::new(move |_, _, cx| {
                    e.update(cx, |v, cx| {
                        if let Some(d) = doze_desk::containers::sheets::clear_exited(&v.state) {
                            cx.emit(super::ContainersEvent::Ask(Box::new(d)));
                        }
                    });
                })),
            )
            .into_any_element(),
        );
    }
    if !v.state.containers.is_empty() {
        right.push(toggle.into_any_element());
    }
    let mut out = div().flex().flex_col().gap(px(14.)).child(parts::head(
        t,
        "Containers",
        &p.summary,
        std::mem::take(right),
    ));
    if p.groups.is_empty() && !v.query.trim().is_empty() {
        out = out.child(
            div()
                .text_color(t.dim)
                .child(s(&doze_desk::containers::filter::nothing(&v.query))),
        );
    } else if p.groups.is_empty() {
        out = out.child(day_one(t, v, cx));
    }
    let (addr_w, selected) = (address_width(p), v.selected.as_deref());
    out.children(p.groups.iter().map(|g| group(t, g, addr_w, selected, cx)))
}

/// Nothing run yet: what the engine is and costs, the command to run a first container, and the two things to do
/// with it (Home's day-one card, which this door now is): copy it, or see how Docker's CLI is pointed here too.
fn day_one(t: &Tokens, v: &ContainersView, cx: &mut Context<ContainersView>) -> gpui::Div {
    use doze_desk::containers::{FIRST_COMMAND, Pane};
    let said = doze_containers_view::home::day_one(v.state.engine.as_ref());
    let (copy, docker) = (cx.entity(), cx.entity());
    let copy = btn(
        t,
        "copy-first-command",
        "Copy the command",
        "",
        Btn::Plain,
        Some(Box::new(move |_, _, cx| {
            crate::outward::copy(cx, FIRST_COMMAND);
            copy.update(cx, |v, cx| v.say("copied the command to the clipboard", cx));
        })),
    );
    let docker = btn(
        t,
        "docker-cli-too",
        "Docker's CLI too…",
        "",
        Btn::Plain,
        Some(Box::new(move |_, _, cx| {
            docker.update(cx, |v, cx| v.show(Pane::Engine, cx));
        })),
    );
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(div().text_color(t.text).child(s(&said)))
        .child(crate::kit::mono(FIRST_COMMAND, ty::SM, t.dim))
        .child(
            div()
                .flex()
                .gap(px(8.))
                .mt(px(4.))
                .child(copy)
                .child(docker),
        )
}
