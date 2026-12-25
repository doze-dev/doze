//! The Map's cards up close, as flow.tsx and `.map` in shell.css drew them, scaled by the zoom (CSS `zoom`: every
//! length together) and placed in the viewport; only the cards in view are built. The captions, and between far and
//! close, the cards' names.

use doze_map::{Card, CardId, Kind, Role};
use gpui::{
    AnyElement, BoxShadow, Context, IntoElement, MouseButton, SharedString, Styled, div, point,
    prelude::*, px,
};

use super::MapView;
use crate::instance::ui::state_mark;
use crate::model::Row;
use crate::outward::Probe as _;
use crate::theme::{Tokens, alpha, mix, ty};
use crate::widgets::{Mono as _, icon};

/// Lengths scaled by the zoom.
#[derive(Clone, Copy)]
pub(crate) struct Z(pub(crate) f32);

impl Z {
    pub(crate) fn p(self, v: f32) -> gpui::Pixels {
        px(v * self.0)
    }
}

/// The state mark every screen draws for a look ([`crate::instance::ui::state_mark`]), at the card's zoom.
pub(crate) fn state_dot(t: &Tokens, size: gpui::Pixels, r: Option<&Row>) -> AnyElement {
    state_mark(
        t,
        r.map(|r| r.look),
        r.is_some_and(|r| r.trouble),
        f32::from(size),
    )
}

/// Beside the state dot of a card whose processes say something is wrong: `!` in the tone of the worst (red for bad,
/// yellow for warn). The dot keeps saying the state; health is not a state.
fn unwell_mark(t: &Tokens, z: Z, u: doze_display::Unwell) -> gpui::Div {
    let c = match u {
        doze_display::Unwell::Bad => t.bad,
        doze_display::Unwell::Warn => t.warn,
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(z.p(14.))
        .rounded_full()
        .bg(crate::theme::mix(c, t.panel, 18.))
        .border_1()
        .border_color(c)
        .text_size(z.p(ty::MICRO))
        .font_weight(ty::HEADING)
        .text_color(c)
        .child(SharedString::from("!"))
}

fn badge(t: &Tokens, z: Z, text: String) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(z.p(14.))
        .px(z.p(4.))
        .rounded(z.p(4.))
        .border_1()
        .border_color(t.line)
        .mono_face()
        .text_size(z.p(ty::MICRO))
        .font_weight(ty::SEMIBOLD)
        .text_color(t.dim)
        .child(SharedString::from(text))
}

/// The scale of a card's switch against the List's: small, where the state dot was.
const SWITCH_SCALE: f32 = 0.6;

/// Under the pointer, a card's state dot becomes a tiny switch: the List's switch, at the card's zoom, doing what the
/// List's does (`MapEvent::Toggle`). A press on it is not a press on the card: it neither selects it nor drags the map.
pub(crate) fn card_switch(
    t: &Tokens,
    z: Z,
    name: &str,
    r: &Row,
    cx: &mut Context<MapView>,
) -> AnyElement {
    let n = name.to_owned();
    div()
        .id(SharedString::from(format!("map-sw-{name}")))
        .flex_none()
        .flex()
        .items_center()
        .cursor_pointer()
        .child(crate::widgets::switch_at(
            t,
            &format!("map/{name}"),
            r.on,
            SWITCH_SCALE * z.0,
            false,
        ))
        .tooltip(crate::widgets::tip(doze_desk::overview::titles::flip(
            r.on, false,
        )))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |_, _, _, cx| {
            cx.stop_propagation();
            cx.emit(super::MapEvent::Toggle(n.clone()));
        }))
        .probe(format!("map-sw-{name}"), if r.on { "on" } else { "off" })
        .into_any_element()
}

/// The top row, as Go's `.top`: dot (or, under the pointer, the card's switch), name, then on an app's card its
/// language and pin, and the memory at the right while it is awake (nothing otherwise: the mark already says the
/// state). A band card has no language or pin.
fn top_row(
    t: &Tokens,
    z: Z,
    (c, r): (&Card, Option<&Row>),
    node: bool,
    sw: Option<AnyElement>,
) -> impl IntoElement {
    let name = div()
        .min_w_0()
        .text_size(z.p(ty::MD))
        .line_height(z.p(ty::LH))
        .font_weight(ty::HEADING)
        .text_color(t.bright)
        .whitespace_nowrap()
        .overflow_hidden()
        .text_ellipsis()
        .child(SharedString::from(c.name.clone()));
    let dot = sw.unwrap_or_else(|| state_dot(t, z.p(8.), r));
    let mut row = div()
        .flex()
        .items_center()
        .gap(z.p(7.))
        .w_full()
        .min_w_0()
        .child(dot)
        .children(r.and_then(|r| r.unwell).map(|u| unwell_mark(t, z, u)))
        .child(name);
    if node && let Some(l) = c.lang {
        row = row.child(badge(t, z, l.badge().to_string()));
    }
    // A collapsed group's card (only a large map collapses one) says how many it stands for.
    if c.members > 1 {
        row = row.child(badge(t, z, format!("×{}", c.members)));
    }
    if node && r.is_some_and(|r| r.pinned) {
        row = row.child(
            div()
                .flex_none()
                .child(icon("icons/pin.svg", 13. * z.0, t.accent)),
        );
    }
    if c.kind == Kind::SharedContainer {
        return row.child(div().flex_1()).child(shared_pill(t, z));
    }
    if let Some(text) = super::state::mem(r) {
        row = row.child(
            div()
                .ml_auto()
                .flex_none()
                .text_size(z.p(ty::SM))
                .text_color(t.dim)
                .font_features(ty::tabular())
                .child(SharedString::from(text)),
        );
    }
    row
}

/// The "shared" pill at the card's zoom.
fn shared_pill(t: &Tokens, z: Z) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(z.p(5.))
        .h(z.p(20.))
        .px(z.p(8.))
        .rounded(z.p(10.))
        .border_1()
        .border_color(crate::shared_mark::pill_border(t))
        .text_size(z.p(ty::XS))
        .text_color(crate::shared_mark::ink(t))
        .child(crate::shared_mark::rings(t, 12. * z.0))
        .child(doze_display::SHARED_MARK)
}

fn frame(t: &Tokens, z: Z, c: &Card, at: (f32, f32), radius: f32) -> gpui::Div {
    div()
        .absolute()
        .left(px(at.0))
        .top(px(at.1))
        .w(z.p(c.rect.w as f32))
        .h(z.p(c.rect.h as f32))
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(z.p(radius))
        .border_1()
        .border_color(t.line)
        .bg(t.panel)
        .text_color(t.text)
        .line_height(z.p(ty::LH))
}

/// The card as a Tab stop (Go: a card is a button; `.node:focus-visible` draws no ring, the selection says it).
fn keyed(f: gpui::Div, m: &MapView, c: &Card) -> gpui::Div {
    match m.card_keys.0.get(&c.name) {
        Some(h) => f.track_focus(h),
        None => f,
    }
}

/// The accent ring, at `a` of its strength (it fades in and out with the hover and the selection).
fn ring(t: &Tokens, z: Z, strong: bool, a: f32) -> Vec<BoxShadow> {
    // Opaque, blended from the well: it fades in without tinting the card it rings.
    let mut v = vec![BoxShadow {
        color: if a >= 1.0 {
            t.accent
        } else {
            mix(t.accent, t.well, a * 100.0)
        },
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(1.),
        inset: false,
    }];
    if strong {
        v.push(BoxShadow {
            color: alpha(t.accent, 0.16 * a),
            offset: point(px(0.), z.p(8.)),
            blur_radius: z.p(24.),
            spread_radius: px(0.),
            inset: false,
        });
    }
    v
}

/// What a card's state says: how hot its ring is (selected or hovered, 0 to 1 as it fades), whether it is the selection,
/// and its opacity under a selection (1, or faded to .32, blending; `super::fade`).
#[derive(Clone, Copy)]
struct Mark {
    hot: f32,
    sel: bool,
    opacity: f32,
}

/// One of what a card uses: ringed in violet when other stacks use it too.
fn chip(t: &Tokens, z: Z, text: &str, (shared, selected): (bool, bool)) -> gpui::Div {
    let d = div()
        .flex()
        .flex_none()
        .items_center()
        .h(z.p(20.))
        .px(z.p(7.))
        .rounded(z.p(10.))
        .text_size(z.p(ty::XS_UP));
    let d = if selected {
        d.bg(t.accent).text_color(t.on_accent)
    } else if shared {
        d.gap(z.p(5.))
            .border_1()
            .border_color(crate::shared_mark::pill_border(t))
            .text_color(crate::shared_mark::ink(t))
            .child(crate::shared_mark::rings(t, 12. * z.0))
    } else {
        d.bg(t.sel).text_color(t.text)
    };
    d.child(SharedString::from(text.to_string()))
}

fn chips(t: &Tokens, z: Z, m: &MapView, c: &Card, mark: Mark) -> gpui::Div {
    let r = m.rows.get(&c.name);
    let mut row = div()
        .flex()
        .items_center()
        .gap(z.p(5.))
        .w_full()
        .overflow_hidden()
        .whitespace_nowrap();
    if c.quiet {
        let (word, color) = match (c.kind, r) {
            (Kind::Task, Some(r)) => (r.look.word().to_string(), t.tone(r.look.tone())),
            // "Shared" is what several stacks use, once this one has such containers.
            _ if m
                .layout
                .cards
                .iter()
                .any(|c| c.kind == Kind::SharedContainer) =>
            {
                ("nothing below".to_string(), t.dim)
            }
            _ => ("no shared services".to_string(), t.dim),
        };
        row = row.child(
            div()
                .flex_none()
                .text_size(z.p(ty::XS_UP))
                .text_color(color)
                .child(SharedString::from(word)),
        );
    }
    for s in &c.chips {
        let shared = m.rows.get(s).is_some_and(|r| r.shared.is_some());
        row = row.child(chip(t, z, s, (shared, mark.sel)));
    }
    if c.more > 0 {
        row = row.child(
            div()
                .flex_none()
                .text_size(z.p(ty::XS_UP))
                .text_color(t.dim)
                .child(SharedString::from(format!("+{}", c.more))),
        );
    }
    if c.fold {
        let f = m.folds.get(&c.name);
        let (glyph, color) = f.map_or(("✓", t.good), |f| (f.glyph, t.tone(f.tone)));
        let title = f.map(|f| SharedString::from(f.title.clone()));
        row = row.child(
            div()
                .id(SharedString::from(format!("fold-{}", c.name)))
                .when_some(title, |d, title| {
                    d.tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(title.clone()).build(window, cx)
                    })
                })
                .ml_auto()
                .flex_none()
                .text_size(z.p(ty::XS_UP))
                .text_color(color)
                .child(glyph),
        );
    }
    row
}

/// Whether a card's service is up (awake, dozing, waking, crashing, a task running): it lifts, and the calls into it
/// are solid; else they are dashed, as its frame is.
pub(crate) fn up(r: Option<&Row>) -> bool {
    use doze_display::Look;
    r.is_some_and(|r| {
        matches!(
            r.look,
            Look::Awake | Look::Dozing | Look::Waking | Look::Crashing | Look::Running
        )
    })
}

/// How lifted a card is, 0 flat to 1 up, easing over 120 ms as it sleeps or wakes (and whether it is moving).
pub(crate) fn lift_of(name: &str, r: Option<&Row>) -> (f32, bool) {
    crate::motion::lift(&format!("card/{name}"), if up(r) { 1. } else { 0. })
}

/// The card's lift: a service that is up lifts off the page, and one asleep, off, paused, failed or a task at rest
/// lies flat, easing between them over 120 ms as it sleeps or wakes; under the accent ring when the card is hot.
fn lifted(t: &Tokens, c: &Card, r: Option<&Row>, ring: Vec<BoxShadow>) -> (Vec<BoxShadow>, bool) {
    let (k, moving) = lift_of(&c.name, r);
    let mut v = ring;
    v.extend(t.lift_at(k));
    (v, moving)
}

/// A small map's card under the pointer: a plain border turns `line2` over 120 ms (Go `.node:hover`); a red or
/// selected one keeps its own.
fn framed_border(t: &Tokens, m: &MapView, c: &Card, border: gpui::Hsla) -> (gpui::Hsla, bool) {
    let over = m
        .framed
        .is_some_and(|id| m.layout.card(id).is_some_and(|f| f.name == c.name));
    let to = if over && border == t.line {
        t.line2
    } else {
        border
    };
    crate::motion::colour(&format!("card/{}", c.name), to)
}

fn node_card(
    t: &Tokens,
    z: Z,
    (m, c): (&MapView, &Card),
    (at, mark): ((f32, f32), Mark),
    sw: Option<AnyElement>,
) -> AnyElement {
    let r = m.rows.get(&c.name);
    let task = c.kind == Kind::Task;
    let mut f = keyed(frame(t, z, c, at, if task { 8. } else { 11. }), m, c)
        .gap(z.p(7.))
        .px(z.p(13.))
        .py(z.p(11.));
    let st = super::state::frame(t, r, task);
    let (border, moving) = framed_border(t, m, c, st.border);
    f = f
        .border_color(border)
        .bg(st.fill)
        .child(crate::motion::tick(moving))
        .probe(format!("card-{}", c.name), c.name.clone());
    if st.dashed {
        f = f.border_dashed();
    }
    let mut rung = Vec::new();
    if mark.hot > 0.0 {
        let was = st.border;
        f = f.border_color(mix(t.accent, was, mark.hot * 100.0));
        // The ring fades with the border: an opaque outline blended from the well to the accent.
        rung = ring(t, z, mark.sel, mark.hot);
    }
    let (shadow, lifting) = lifted(t, c, r, rung);
    f = f.shadow(shadow).child(crate::motion::tick(lifting));
    f.when(mark.opacity < 1.0, |d| d.opacity(mark.opacity))
        .child(top_row(t, z, (c, r), true, sw))
        .child(chips(t, z, m, c, mark))
        .into_any_element()
}

/// "used by 1 · api", at the foot of a card in the band.
fn used_by(t: &Tokens, m: &MapView, c: &Card) -> gpui::Div {
    let users = c.uses.len();
    let used = div()
        .flex()
        .child(
            div()
                .font_weight(ty::SEMIBOLD)
                .text_color(t.text)
                .child(SharedString::from(match users {
                    0 => "nothing uses it".to_string(),
                    n => format!("used by {n}"),
                })),
        );
    match c.uses.first().and_then(|u| m.layout.card(*u)) {
        Some(u) if users == 1 => used.child(SharedString::from(format!(" · {}", u.name))),
        _ => used,
    }
}

fn shared_card(
    t: &Tokens,
    z: Z,
    (m, c): (&MapView, &Card),
    (at, mark): ((f32, f32), Mark),
    sw: Option<AnyElement>,
) -> AnyElement {
    let r = m.rows.get(&c.name);
    let mut f = keyed(frame(t, z, c, at, 11.), m, c)
        .gap(z.p(3.))
        .px(z.p(13.))
        .py(z.p(10.));
    let theirs = c.kind == Kind::SharedContainer;
    let mut st = super::state::frame(t, r, false);
    if theirs {
        // Dashed whatever its state: it stands outside this stack.
        st.dashed = true;
        if st.border == t.line {
            st.border = crate::shared_mark::pill_border(t);
        }
    }
    let (border, moving) = framed_border(t, m, c, st.border);
    f = f
        .border_color(border)
        .bg(st.fill)
        .child(crate::motion::tick(moving))
        .probe(format!("card-{}", c.name), c.name.clone());
    if st.dashed {
        f = f.border_dashed();
    }
    let mut rung = Vec::new();
    if mark.hot > 0.0 {
        let was = st.border;
        f = f.border_color(mix(t.accent, was, mark.hot * 100.0));
        rung = ring(t, z, false, mark.hot);
    }
    let (shadow, lifting) = lifted(t, c, r, rung);
    f = f.shadow(shadow).child(crate::motion::tick(lifting));
    let line = || {
        div()
            .w_full()
            .text_size(z.p(ty::SM))
            .line_height(z.p(ty::LH))
            .text_color(t.dim)
            .whitespace_nowrap()
            .overflow_hidden()
    };
    let what = match (c.kind, r.map(|r| r.engine.clone())) {
        (Kind::Service, _) => "brought in by you".to_string(),
        // A container block: its own word, never a module's engine (the engine there is the containers engine).
        (Kind::Container, _) => "container".to_string(),
        (_, Some(e)) if !e.is_empty() => e,
        _ => "module".to_string(),
    };
    if theirs {
        // Its connections are every stack's together: which are from here is not known, so the apps are counted apart.
        let apps = match c.uses.len() {
            0 => "no app here uses it".to_owned(),
            1 => "1 app here".to_owned(),
            n => format!("{n} apps here"),
        };
        // Which one it is: two of one image are told apart by it.
        let apps = match r.and_then(|r| r.shared.as_deref()) {
            Some(name) => format!("{name} · {apps}"),
            None => apps,
        };
        let now = r.map(|r| r.because.clone()).unwrap_or_default();
        return f
            .when(mark.opacity < 1.0, |d| d.opacity(mark.opacity))
            .child(top_row(t, z, (c, r), false, sw))
            .child(line().child(SharedString::from(apps)))
            .child(line().child(SharedString::from(now)))
            .into_any_element();
    }
    let used = used_by(t, m, c);
    f.when(mark.opacity < 1.0, |d| d.opacity(mark.opacity))
        .child(top_row(t, z, (c, r), false, sw))
        .child(line().child(SharedString::from(what)))
        .child(line().child(used))
        .into_any_element()
}

/// The card under the pointer (framed on a small map, hovered on a large one), if its service has a switch to flip.
fn switched(m: &MapView, id: CardId) -> Option<&Row> {
    let over = m.framed == Some(id) || m.hover == Some(id);
    let c = m
        .layout
        .card(id)
        .filter(|c| over && m.running && c.members <= 1)?;
    m.rows.get(&c.name).filter(|r| r.flips)
}

/// The cards in view.
pub(crate) fn cards(
    t: &Tokens,
    m: &MapView,
    vis: &[CardId],
    on: Option<&[bool]>,
    cx: &mut Context<MapView>,
) -> Vec<AnyElement> {
    let z = Z(m.cam.zoom);
    let now = std::time::Instant::now();
    let (pl, ph) = (m.fades.lit(now), m.fades.hover(now));
    vis.iter()
        .filter_map(|&id| {
            let c = m.layout.card(id)?;
            let at = m.cam.to_screen(c.rect.x, c.rect.y);
            let sw = switched(m, id).map(|r| card_switch(t, z, &c.name, r, cx));
            let lit_here = on.map(|on| on.get(id.ix()).copied().unwrap_or(false));
            let sel = m.lit == Some(id);
            let mark = Mark {
                hot: if sel {
                    pl
                } else {
                    m.fades.heat(id, m.hover, ph)
                },
                sel,
                opacity: m.fades.opacity(on, id.ix(), pl),
            };
            Some(if c.role == Role::Shared {
                // A shared card lights when the selection uses it.
                let used = lit_here == Some(true)
                    && m.lit
                        .and_then(|l| m.layout.card(l))
                        .is_some_and(|lc| lc.role != Role::Shared);
                shared_card(
                    t,
                    z,
                    (m, c),
                    (
                        at,
                        Mark {
                            hot: if used { mark.hot.max(pl) } else { mark.hot },
                            ..mark
                        },
                    ),
                    sw,
                )
            } else {
                node_card(t, z, (m, c), (at, mark), sw)
            })
        })
        .collect()
}
