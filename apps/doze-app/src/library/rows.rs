//! The Library's table (`.lib`, `.lrow`): a row a stack, its dot, name and folder, its figures, its addresses, when it
//! was last up, its switch and its menu.

use doze_desk::containers::Section;
use doze_desk::library::LibStack;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px};

use super::LibraryView;
use crate::kit::{heading, need, pill, s, tone};
use crate::outward::Probe as _;
use crate::theme::{Tokens, ty};
use crate::widgets::{Mono as _, dot, sel_bar, switch};

/// The columns' widths: the dot, then name / running / made of / addresses share the rest, then last and the
/// controls.
const DOT_W: f32 = 10.;
const WHEN_W: f32 = 96.;
const ACT_W: f32 = 118.;

fn cols<E: ParentElement>(row: E, cells: [AnyElement; 7]) -> E {
    let [d, name, fig, made, pills, when, act] = cells;
    row.child(div().w(px(DOT_W)).flex_none().child(d))
        // The least each column takes fits Home at the narrowest window (760 px), switch and menu included.
        .child(div().flex_1().min_w(px(120.)).child(name))
        .child(div().flex_1().min_w(px(130.)).child(fig))
        .child(div().flex_1().min_w(px(100.)).child(made))
        .child(div().flex_1().min_w(px(100.)).child(pills))
        .child(div().w(px(WHEN_W)).flex_none().child(when))
        .child(div().w(px(ACT_W)).flex_none().child(act))
}

/// One section's table: the stacks, or the containers outside them, in the same columns.
pub(super) fn table(
    t: &Tokens,
    v: &LibraryView,
    section: Section,
    cx: &mut Context<LibraryView>,
) -> impl IntoElement {
    let (rows, first) = match section {
        Section::Stacks => (&v.lib.stacks, "Stack"),
        // A row is a Compose project or a container on its own: its name, not "Project".
        Section::Containers => (&v.lib.containers, "Name"),
    };
    let head = |text: &str| heading(text, t.dim, ty::SEMIBOLD, 0.55).into_any_element();
    let header = cols(
        div()
            .flex()
            .items_center()
            .gap(px(14.))
            .px(px(16.))
            .pl(px(14.))
            .py(px(7.))
            .bg(t.well)
            .rounded_t(px(10.)),
        [
            div().into_any_element(),
            head(first),
            // What each row holds is its state (`2 awake · 1 asleep`, `asleep · wakes on use`), not what runs.
            head("State"),
            head("Made of"),
            head("Addresses"),
            div()
                .flex()
                .justify_end()
                .child(head("Up"))
                .into_any_element(),
            div().into_any_element(),
        ],
    );
    let mut table = div()
        .flex()
        .flex_col()
        .flex_none()
        .mx(px(28.))
        .rounded(px(10.))
        .border_1()
        .border_color(t.line)
        .bg(t.panel)
        .shadow(t.lift())
        .child(header);
    let n = rows.len();
    for (i, st) in rows.iter().enumerate() {
        table = table.child(row(t, v, st, (section, i + 1 == n), cx));
    }
    table
}

fn row(
    t: &Tokens,
    v: &LibraryView,
    st: &LibStack,
    (section, last): (Section, bool),
    cx: &mut Context<LibraryView>,
) -> impl IntoElement {
    let stack = section == Section::Stacks;
    let selected = v.selected.as_deref() == Some(st.key.as_str());
    let busy = super::act::busy(&st.key, cx);
    let (shown, sleeping) = super::act::busy_shown(&st.key, cx);
    let menu = v.menu.as_deref() == Some(st.key.as_str());
    let pad = v.density.pad();
    let key = st.key.clone();
    let (k1, k2) = (key.clone(), key.clone());
    let dot_c = crate::kit::dot_tone(t, st.dot);
    // `.lrow`: selected is `sel` with the accent bar at its left edge, hovered `sel` alone, easing over 120 ms.
    let hid = format!("lrow/{key}");
    let row_bg = if selected || crate::motion::hovered(&hid) {
        t.sel
    } else {
        gpui::transparent_black()
    };
    let (row_bg, bg_moving) = crate::motion::colour(&hid, row_bg);
    let bar = selected.then(|| sel_bar(t, 0.).when(last, |d| d.rounded_bl(px(10.))));
    let base = div()
        .id(gpui::SharedString::from(format!("lrow-{key}")))
        .relative()
        .flex()
        .items_center()
        .gap(px(14.))
        .pl(px(14.))
        .pr(px(16.))
        .py(px(pad))
        .border_t_1()
        .border_color(t.line)
        .when(last, |d| d.rounded_b(px(10.)))
        .bg(row_bg)
        .children(bar)
        .child(crate::motion::tick(bg_moving))
        .on_click(cx.listener(move |this, e: &gpui::ClickEvent, _, cx| {
            if !stack {
                // A project's or a container's row opens the Containers tab: there is one place they are listed.
                this.open_containers(cx);
            } else if e.click_count() >= 2 {
                this.open(&k1, cx);
            } else {
                this.select(&k1, cx);
            }
        }));
    let base = crate::motion::track(base, &hid);
    let cells = [
        dot(dot_c).into_any_element(),
        name(t, st, (v.density.pad() < 8., stack)).into_any_element(),
        fig(t, st).into_any_element(),
        made(t, st).into_any_element(),
        pills(t, st, cx).into_any_element(),
        div()
            .flex()
            .justify_end()
            .text_size(px(ty::SM))
            .text_color(if shown.is_some() { t.cool } else { t.dim })
            .whitespace_nowrap()
            .child(shown.map_or_else(|| st.when.clone(), |b| format!("{}…", b.word())))
            .into_any_element(),
        if stack {
            act(t, st, (menu, busy, sleeping), &k2, cx).into_any_element()
        } else {
            div().into_any_element()
        },
    ];
    let mut r = cols(base, cells);
    if menu {
        r = r.child(super::menu::menu(t, st, (52., busy.is_some()), cx));
    }
    r
}

/// What it is made of: `4 modules · 9 apps · 1 container`, `3 containers`, an image.
fn made(t: &Tokens, st: &LibStack) -> impl IntoElement {
    div()
        .min_w_0()
        .text_size(px(ty::SM))
        .line_height(px(ty::LH_18))
        .text_color(t.text)
        .max_h(px(36.))
        .overflow_hidden()
        .child(s(&st.made))
}

fn name(t: &Tokens, st: &LibStack, (tight, stack): (bool, bool)) -> impl IntoElement {
    let dir = if !stack {
        div().child(s(&st.dir))
    } else if st.dir.is_empty() {
        div().child("run by an older doze")
    } else {
        div()
            .flex()
            .min_w_0()
            .child(
                // The folder's end shows, where the stack's own name is: cut at its start with "…" where the column
                // ends (Go's `.lrow .dir .p`, drawn right to left), home already written as ~.
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_start()
                    .child(s(&st.dir)),
            )
            .child(
                div()
                    .flex_none()
                    .child(s(&format!(" · {} declared", st.declared))),
            )
    };
    div()
        .flex()
        .flex_col()
        .gap(px(if tight { 0. } else { 2. }))
        .min_w_0()
        .child(
            div()
                .text_size(px(ty::MD))
                .font_weight(ty::HEADING)
                .text_color(if st.running { t.bright } else { t.text })
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(s(&st.name)),
        )
        .child(
            dir.mono_face()
                .text_size(px(ty::SM))
                .text_color(t.dim)
                .whitespace_nowrap()
                .overflow_hidden(),
        )
}

fn fig(t: &Tokens, st: &LibStack) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .min_w_0()
        .font_features(ty::tabular())
        .text_size(px(ty::SM))
        .whitespace_nowrap()
        .child(
            div()
                .overflow_hidden()
                .text_ellipsis()
                .child(bits(t, &st.fig)),
        )
        .child(
            div()
                .text_size(px(ty::XS))
                .text_color(t.dim)
                .overflow_hidden()
                .text_ellipsis()
                .child(s(&st.sub)),
        )
}

fn pills(t: &Tokens, st: &LibStack, cx: &mut Context<LibraryView>) -> impl IntoElement {
    let mut p = div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .min_w_0()
        .max_h(px(50.))
        .overflow_hidden();
    let red = [&st.missing, &st.broken, &st.need]
        .into_iter()
        .find(|x| !x.is_empty());
    if let Some(r) = red {
        let mut pill = need(t, r);
        if !st.missing.is_empty() {
            // Go: the gone folder's pill carries "Remove…" (asks first), off while the stack is busy.
            let busy = super::act::busy(&st.key, cx).is_some();
            let k = st.key.clone();
            pill = pill.child(
                div()
                    .id(gpui::SharedString::from(format!("remove-{}", st.key)))
                    .flex_none()
                    .text_color(t.cool)
                    .underline()
                    .text_decoration_color(crate::theme::alpha(t.cool, 0.4))
                    .when(busy, |d| d.opacity(0.5))
                    .when(!busy, |d| d.cursor_pointer())
                    .child("Remove…")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if super::act::busy(&k, cx).is_none() {
                            this.act(&k, doze_desk::act::StackAction::Remove, cx);
                        }
                    })),
            );
        }
        p = p.child(pill);
    }
    // Each address opens in the browser and says so (Go `AddrPill`); one whose domain is not set up here is no link.
    for (i, a) in st.addresses.iter().enumerate() {
        let url = a.url.clone();
        let id = format!("pill-{}-{i}", st.name);
        let title = gpui::SharedString::from(a.title());
        p = p.child(
            pill(t, &a.text, a.up, a.up && !a.url.is_empty())
                .id(gpui::SharedString::from(id.clone()))
                .when(!url.is_empty(), |d| d.cursor_pointer())
                .probe(id, a.text.clone())
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(title.clone()).build(window, cx)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if !url.is_empty() {
                        crate::outward::open_url(cx, &url);
                        this.say(&format!("opened {url}"), cx);
                    }
                })),
        );
    }
    if st.more > 0 {
        p = p.child(pill(t, &format!("+{}", st.more), false, false));
    }
    p
}

fn act(
    t: &Tokens,
    st: &LibStack,
    (menu, busy, sleeping): (bool, Option<doze_desk::act::Busy>, bool),
    key: &str,
    cx: &mut Context<LibraryView>,
) -> impl IntoElement {
    use super::menu::Moon;
    let k = key.to_owned();
    let k_sw = key.to_owned();
    let k_moon = key.to_owned();
    let moon = if !st.running {
        Moon::Hidden
    } else if sleeping {
        Moon::Working
    } else if busy.is_some() || !st.live || st.dot == "z" {
        Moon::Off
    } else {
        Moon::Ready
    };
    div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(4.))
        .child(super::menu::moon(
            t,
            &format!("moon-{key}"),
            moon,
            move |this: &mut LibraryView, cx| this.sleep_all(&k_moon, cx),
            cx,
        ))
        .child(
            div()
                .id(gpui::SharedString::from(format!("sw-{key}")))
                .cursor_pointer()
                .child(switch(
                    t,
                    &format!("lib/{key}"),
                    busy.map_or(st.running, doze_desk::act::Busy::heading_up),
                    true,
                    busy.is_some() || super::act::switch_off(st),
                ))
                .when_some(super::act::switch_title(st, busy), |d, w| {
                    d.tooltip(crate::widgets::tip(w))
                })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(&k_sw, cx))),
        )
        .child(super::menu::more(
            t,
            gpui::SharedString::from(format!("more-{key}")),
            menu,
            move |this: &mut LibraryView, _| {
                this.menu = if this.menu.as_deref() == Some(k.as_str()) {
                    None
                } else {
                    Some(k.clone())
                };
            },
            cx,
        ))
}

/// Toned runs as one text, so the line is cut with an ellipsis where the column ends.
fn bits(t: &Tokens, fig: &[doze_desk::library::Bit]) -> gpui::StyledText {
    let mut text = String::new();
    let mut runs = Vec::new();
    for b in fig {
        let start = text.len();
        text.push_str(&b.text);
        let style = gpui::HighlightStyle {
            color: Some(tone(t, b.tone)),
            ..Default::default()
        };
        runs.push((start..text.len(), style));
    }
    gpui::StyledText::new(text).with_highlights(runs)
}
