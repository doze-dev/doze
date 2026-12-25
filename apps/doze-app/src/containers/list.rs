//! Storyboard app-06: the containers by group (Compose projects, stacks, the rest), each a stack List view's row:
//! mark, name, the state word and why, image, address, memory, switch. The switch is start and stop; a sleeping
//! container's switch stays on, because asleep is not off.

use doze_containers_view::container::SLEPT;
use doze_desk::containers::{ListGroup, ListPage};
use doze_desk::overview::Row;
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px};

use super::{ContainersView, PageTab, parts};
use crate::kit::{Btn, btn, s};
use crate::overview::tiles::{row_dot, word_tone};
use crate::theme::{Tokens, ty};
use crate::widgets::{Mono as _, switch};

/// The state word in its tone, and why (or, while an ask is under way, what it is doing, in the cool tone and
/// alone): wide enough for the longest the view says with its figure whole
/// (`awake · woken by a connection · 702 ms`, moves-01) when the row has room. Beside a long image it gives way, its
/// why cut, so the image is whole (`image_width`). In a window narrower than [`WIDE`] the why takes a second line.
fn state(t: &Tokens, r: &Row, wide: bool) -> gpui::Div {
    let (word, tone) = if r.doing.is_empty() {
        (r.look.word, word_tone(t, r))
    } else {
        (r.doing, t.cool)
    };
    let why = if r.because.is_empty() || !r.doing.is_empty() {
        String::new()
    } else {
        format!(" · {}", r.because)
    };
    let cell = div()
        .w(px(STATE_W))
        // It gives way in a narrow window (Home's Containers tab at 900 px), so the address stays whole.
        .min_w(px(90.))
        .flex_shrink(1.);
    if !wide {
        let because = if why.is_empty() { "" } else { &r.because };
        return cell
            .line_clamp(2)
            .text_ellipsis()
            .text_color(if r.trouble { t.bad } else { t.dim })
            .child(crate::kit::word_line(word, tone, &[because]));
    }
    cell.flex()
        .whitespace_nowrap()
        .overflow_hidden()
        .child(
            div()
                .flex_none()
                .font_weight(ty::SEMIBOLD)
                .text_color(tone)
                .child(word),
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

/// The Containers screen's fixed columns: the name, the image's least, Created, the switch and the ⋯. In a window
/// narrower than [`WIDE`] the image's column gives way first and Created goes (as `top`'s columns leave).
pub(super) const WIDE: f32 = 1180.;
/// In a window narrower than this the address goes too, and what is left of the image, so that a name is whole: it is what tells two of one image
/// apart. The row's menu and its page still have the address.
pub(super) const ADDRESSED: f32 = 900.;
/// The least a name takes without the address: about 13 characters.
const NAME_MIN: f32 = 110.;
pub(super) const NAME_W: f32 = 170.;
pub(super) const IMAGE_MIN: f32 = 90.;
/// The most the image's least grows to for a long name ([`image_width`]): about 26 characters.
pub(super) const IMAGE_MAX: f32 = 200.;
pub(super) const CREATED_W: f32 = 56.;
/// The memory column: `46 MB`, or an asleep one's figure over `when it slept` in the smaller size.
pub(super) const MEM_W: f32 = 70.;
pub(super) const SWITCH_W: f32 = 34.;
pub(super) const STATE_W: f32 = 300.;
/// The least the address takes in a window narrower than [`WIDE`]: there, at the app's least width, the whole of
/// a long address does not fit beside the rest, so it is cut too (a click still copies it whole).
pub(super) const ADDR_MIN: f32 = 90.;

/// The least the name's column takes: beside the address it gives way with the state, without it a name is whole.
pub(super) fn name_min(addressed: bool) -> f32 {
    if addressed { 60. } else { NAME_MIN }
}

/// The space between a row's cells (and their headers): closer in a window narrower than [`WIDE`], so the row fits
/// its card at the app's least width.
pub(super) fn cell_gap(wide: bool) -> f32 {
    if wide { 14. } else { 10. }
}

/// How a container's row is drawn: on the Containers screen (its state and image, its switch), or on Home (what it is
/// part of in their place, no switch, dimmed while the engine sleeps).
pub(crate) struct Shape<'a> {
    pub(crate) name_w: f32,
    pub(crate) name_min: f32,
    pub(crate) addr_w: f32,
    pub(crate) selected: bool,
    /// Home: `blog · compose` and its column's width, in place of the state and the image.
    pub(crate) part: Option<(&'a str, f32)>,
    pub(crate) dimmed: bool,
    /// The least the image's column takes: 0 lets it give way first (a narrow window, Home).
    pub(crate) image_min: f32,
    /// The space between its cells ([`cell_gap`]).
    pub(crate) gap: f32,
    /// Every column has its room ([`WIDE`]); without it the state takes two lines.
    pub(crate) wide: bool,
}

/// The row's middle: the state word and why, and the image; or, on Home, what the container is part of.
fn middle(
    t: &Tokens,
    r: &Row,
    (part, image_min, wide): (Option<(&str, f32)>, f32, bool),
) -> Vec<AnyElement> {
    match part {
        Some((part, w)) => vec![
            div()
                .w(px(w))
                .min_w(px(40.))
                .flex_shrink(1.)
                .text_size(px(ty::SM_UP))
                .text_color(t.dim)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(s(part))
                .into_any_element(),
        ],
        None => vec![
            state(t, r, wide).into_any_element(),
            cell(&r.engine, None, t.dim)
                .min_w(px(image_min))
                .into_any_element(),
        ],
    }
}

/// What the Containers screen puts in a row beyond Home's: its address as a door (row_menu), and the cells after
/// the memory (created, the switch, the ⋯).
#[derive(Default)]
pub(crate) struct Cells {
    pub(crate) addr: Option<AnyElement>,
    pub(crate) tail: Vec<AnyElement>,
}

/// A container's row, the one the Containers screen and Home both draw: mark, name, the state word and why (or
/// what it is part of), image, address (cut only in a narrow window), memory, and what the screen adds after it.
pub(crate) fn row_el(
    t: &Tokens,
    r: &Row,
    shape: &Shape<'_>,
    open: crate::kit::Click,
    cells: Cells,
) -> AnyElement {
    let addr = cells
        .addr
        .unwrap_or_else(|| cell(&r.address, Some(shape.addr_w), t.text).into_any_element());
    div()
        .id(SharedString::from(format!("ct-row-{}", r.name)))
        .relative()
        .flex()
        .items_center()
        .gap(px(shape.gap))
        .min_h(px(40.))
        .py(px(5.))
        .px(px(16.))
        .border_t_1()
        .border_color(t.line)
        .cursor_pointer()
        .when(shape.dimmed, |d| d.opacity(0.6))
        .when(shape.selected, |d| d.bg(t.sel))
        .hover(|d| d.bg(t.sel))
        .on_click(open)
        .child(div().w(px(10.)).flex_none().child(row_dot(t, r)))
        .child(
            div()
                .w(px(shape.name_w))
                .min_w(px(shape.name_min))
                .flex_shrink(1.)
                .text_size(px(ty::MD))
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bright)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(s(&r.name)),
        )
        .children(
            // Where the address went the image has no room either: the state takes its place.
            middle(t, r, (shape.part, shape.image_min, shape.wide))
                .into_iter()
                .take(if shape.addr_w > 0. { 2 } else { 1 }),
        )
        .when(shape.addr_w > 0., |d| d.child(addr))
        // On Home the columns are as wide as what they hold, so the slack goes before the memory, at the right.
        .when(shape.part.is_some(), |d| d.child(div().flex_1()))
        .child(memory(t, &r.mem))
        .children(cells.tail)
        .into_any_element()
}

/// The memory cell, dim: the figure, and under it what it is when it is not held now (`3 MB` over `when it
/// slept`: owner, 2026-12-14, `[3 MB]` did not say), so the column keeps its width ([`MEM_W`]) and a narrow
/// window's row still fits its card.
fn memory(t: &Tokens, mem: &str) -> gpui::Div {
    let (figure, note) = match mem.strip_suffix(SLEPT) {
        Some(figure) => (figure.trim_end(), Some(SLEPT)),
        None => (mem, None),
    };
    div()
        .w(px(MEM_W))
        .flex_none()
        .flex()
        .flex_col()
        .items_end()
        .whitespace_nowrap()
        .text_color(t.dim)
        .child(
            div()
                .text_size(px(ty::SM_UP))
                .font_features(ty::tabular())
                .child(s(figure)),
        )
        .when_some(note, |d, n| {
            d.child(
                div()
                    .text_size(px(ty::XS))
                    .line_height(px(ty::LH_13))
                    .child(n),
            )
        })
}

fn row(
    t: &Tokens,
    v: &ContainersView,
    r: &Row,
    Cols {
        addr: addr_w,
        image_min,
    }: Cols,
    cx: &mut Context<ContainersView>,
) -> AnyElement {
    let (e, name, flipped) = (cx.entity(), r.name.clone(), r.clone());
    let open: crate::kit::Click = {
        let (e, name) = (e.clone(), r.opens().to_owned());
        Box::new(move |_, _, cx| e.update(cx, |v, cx| v.open(&name, PageTab::Overview, cx)))
    };
    // Under way: a spinner where the switch is, the switch's size, so nothing beside it moves; a press asks nothing.
    let turning = v.acts.busy(&name).is_some() || v.shared_doing(&r.shared).is_some();
    let flip = div()
        .id(SharedString::from(format!("ct-sw-{name}")))
        .w(px(SWITCH_W))
        .h(px(18.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            e.update(cx, |v, cx| v.flip(&flipped, cx));
        })
        .when(turning, |d| {
            d.child(crate::widgets::spinner(
                SharedString::from(format!("ct-spin-{}", r.name)),
                14.,
                t.cool,
            ))
        })
        .when(!turning, |d| {
            d.child(switch(
                t,
                &format!("containers/{}", r.name),
                r.on,
                false,
                false,
            ))
        });
    let created = div()
        .w(px(CREATED_W))
        .flex_none()
        .flex()
        .justify_end()
        .text_size(px(ty::SM_UP))
        .font_features(ty::tabular())
        .text_color(t.dim)
        .child(s(&r.up));
    let shape = Shape {
        name_w: NAME_W,
        name_min: name_min(v.addressed),
        addr_w,
        selected: v.selected.as_deref() == Some(r.opens()),
        part: None,
        dimmed: false,
        image_min,
        gap: cell_gap(v.wide),
        wide: v.wide,
    };
    let cells = Cells {
        addr: Some(super::row_menu::address_cell(t, v, r, addr_w, cx)),
        tail: vec![created.into_any_element(), flip.into_any_element()]
            .into_iter()
            .skip(usize::from(!v.wide))
            .chain([super::row_menu::menu_button(t, v, r, cx)])
            .collect(),
    };
    row_el(t, r, &shape, open, cells)
}

/// The address column, as wide as the longest address shown so that none is cut: an address is what a person
/// copies, so the image's column gives way instead. A monospace cell's advance at its size is 0.6 em; the bounds keep
/// a page of short `localhost:` ports from squeezing the column and a freak name from taking the row.
pub(crate) fn address_width<'a>(rows: impl Iterator<Item = &'a Row>) -> f32 {
    let longest = rows.map(|r| r.address.chars().count()).max().unwrap_or(0);
    #[allow(clippy::cast_precision_loss)] // WHY: a character count, far under 2^24
    let w = longest as f32 * ty::SM * 0.6 + 12.;
    w.clamp(140., 360.)
}

/// The image column's least in a wide window: as wide as the longest image shown, so that an ordinary name
/// (`busybox:latest`, `postgres:17-alpine`) is whole; the state's column, whose words are mostly short, gives way
/// instead (it was cut to `busybox:lat…` at 1280 px with the state's column half empty). Bounded as the address is:
/// never under [`IMAGE_MIN`], and a registry path past [`IMAGE_MAX`] is cut rather than take the state's room.
pub(super) fn image_width<'a>(rows: impl Iterator<Item = &'a Row>) -> f32 {
    let longest = rows.map(|r| r.engine.chars().count()).max().unwrap_or(0);
    #[allow(clippy::cast_precision_loss)] // WHY: a character count, far under 2^24
    let w = longest as f32 * ty::SM * 0.6 + 12.;
    w.clamp(IMAGE_MIN, IMAGE_MAX)
}

/// The widths the rows and their headers share, from what the page shows: the address column's, and the least the
/// image's takes (0 in a window narrower than [`WIDE`], where it gives way first).
#[derive(Clone, Copy)]
pub(super) struct Cols {
    pub(super) addr: f32,
    pub(super) image_min: f32,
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
    v: &ContainersView,
    g: &ListGroup,
    cols: Cols,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let open = !v.folded.contains(&g.key);
    let theirs = g.key == doze_desk::shared::GROUP;
    let rows: Vec<AnyElement> = if open {
        g.rows.iter().map(|r| row(t, v, r, cols, cx)).collect()
    } else {
        Vec::new()
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .rounded(px(10.))
        .border_1()
        .border_color(if theirs {
            crate::shared_mark::border(t)
        } else {
            t.line
        })
        .bg(t.panel)
        .child(super::project::head(t, v, g, cx))
        .children(rows)
}

/// The page: its head (the summary, the Filter box), the list head's filters and columns, then the groups. The
/// filters alone say what shows (owner, 2026-12-14): All is every container, the stopped too.
pub(super) fn page(
    t: &Tokens,
    v: &ContainersView,
    p: &ListPage,
    filter_on: bool,
    cx: &mut Context<ContainersView>,
) -> gpui::Div {
    let right: Vec<AnyElement> = super::keys::filter_box(t, v, filter_on)
        .filter(|_| !p.groups.is_empty() || !v.query.trim().is_empty())
        .map(IntoElement::into_any_element)
        .into_iter()
        .collect();
    let mut out = div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .when_some(v.fold_floor, |d, f| d.min_h(px(f)))
        .child(parts::head(t, "Containers", &p.summary, right));
    if p.groups.is_empty() && !v.query.trim().is_empty() {
        out = out.child(
            div()
                .text_color(t.dim)
                .child(s(&doze_desk::containers::filter::nothing(&v.query))),
        );
    } else if p.groups.is_empty() {
        out = out.child(day_one(t, v, cx));
    }
    let all = || p.groups.iter().flat_map(|g| g.rows.iter());
    let cols = Cols {
        addr: if v.addressed {
            address_width(all())
        } else {
            0.
        },
        image_min: if v.wide { image_width(all()) } else { 0. },
    };
    out = out.children(super::list_head::toolbar(t, v, cx));
    if !p.groups.is_empty() {
        out = out.child(super::list_head::columns(t, v, cols, cx));
    }
    out.children(p.groups.iter().map(|g| group(t, v, g, cols, cx)))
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
            copy.update(cx, |v, cx| {
                v.say(doze_containers_view::home::COPIED_COMMAND, cx)
            });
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(images: &[&str]) -> Vec<Row> {
        images
            .iter()
            .map(|i| Row {
                engine: (*i).to_owned(),
                ..Row::default()
            })
            .collect()
    }

    #[test]
    fn the_image_column_holds_its_longest_ordinary_name_whole() {
        let w = |images: &[&str]| image_width(rows(images).iter());
        let need = |name: &str| {
            #[allow(clippy::cast_precision_loss)] // WHY: a character count, far under 2^24
            let n = name.chars().count() as f32;
            n * ty::SM * 0.6
        };
        assert!(w(&["busybox", "busybox:latest"]) >= need("busybox:latest"));
        assert!(w(&["postgres:17-alpine"]) >= need("postgres:17-alpine"));
        assert!(
            (w(&["alpine"]) - IMAGE_MIN).abs() < f32::EPSILON,
            "never under the least"
        );
        let long = "ghcr.io/some-organisation/some-service-image:2026.12.14";
        assert!(
            (w(&[long]) - IMAGE_MAX).abs() < f32::EPSILON,
            "a registry path is cut"
        );
        assert!((w(&[]) - IMAGE_MIN).abs() < f32::EPSILON);
    }
}
