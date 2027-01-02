//! The small parts every page draws, each from a rule in shell.css (named in
//! its doc line). Plain functions returning elements: no state, no hidden magic.

use gpui::{
    AnyElement, FontWeight, Hsla, IntoElement, SharedString, Styled, div, prelude::*, px, svg,
};

use crate::theme::{Tokens, ty};

pub(crate) const MONO_FAMILY: &str = "Geist Mono";
pub(crate) const UI_FAMILY: &str = "Geist";

/// The width of the list at a page's left: a stack's instances, Settings' sections, the Containers tab's pages and
/// its engine corner. One width, so the column does not jump between tabs.
pub(crate) const SIDE_W: f32 = 224.;

/// `.mono, code, kbd`: the mono face, its ligatures off (Go `font-variant-ligatures: none`), so `//`, `->` and `!=`
/// in an address or a command read as typed. The words inside inherit both.
pub(crate) trait Mono: Styled + Sized {
    fn mono_face(self) -> Self {
        self.font_family(MONO_FAMILY)
            .font_features(gpui::FontFeatures::disable_ligatures())
    }
}

impl<T: Styled> Mono for T {}

/// An action under way, where it was asked for (a row's or a tile's switch, the head's status line): a ring with a lit
/// quarter, turning once every 900 ms in steps ([`crate::motion::WORKING_FPS`]); a still ring when motion is reduced.
/// It draws frames only while it shows.
pub(crate) fn spinner(id: impl Into<gpui::ElementId>, size: f32, color: Hsla) -> AnyElement {
    use gpui::AnimationExt as _;
    let ring = svg()
        .path("icons/spin.svg")
        .size(px(size))
        .flex_none()
        .text_color(color);
    if crate::motion::reduced() {
        return ring.into_any_element();
    }
    ring.with_animation(
        id,
        gpui::Animation::new(std::time::Duration::from_millis(900))
            .repeat()
            .with_max_fps(crate::motion::WORKING_FPS),
        |s, p| s.with_transformation(gpui::Transformation::rotate(gpui::percentage(p))),
    )
    .into_any_element()
}

/// An SVG icon (assets.rs) in a colour, `size` square.
pub(crate) fn icon(path: &'static str, size: f32, color: Hsla) -> impl IntoElement {
    svg()
        .path(path)
        .size(px(size))
        .flex_none()
        .text_color(color)
}

/// A small heading (Go's `.gl`, `.qh`, a card's `h3`): in sentence case as it is written, never in capitals (owner
/// rule: no all-caps eyebrows), so it carries no letter-spacing either.
pub(crate) fn small_heading(
    text: &str,
    size: f32,
    weight: FontWeight,
    color: Hsla,
) -> impl IntoElement {
    div()
        .flex_none()
        .whitespace_nowrap()
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
        .child(SharedString::from(text.to_owned()))
}

/// A hover title (Go's `title=`): a tooltip with `words`, for `.tooltip(tip(...))` on an element with an id. GPUI has
/// no accessibility tree, so Go's `aria-label`s have no counterpart; the title is what a pointer still gets.
pub(crate) fn tip(
    words: impl Into<SharedString>,
) -> impl Fn(&mut gpui::Window, &mut gpui::App) -> gpui::AnyView + 'static {
    let words: SharedString = words.into();
    move |window, cx| gpui_component::tooltip::Tooltip::new(words.clone()).build(window, cx)
}

/// Go `.filter, .input` (`transition: border-color 120ms`, tinted `:focus-within`): the frame colour of the text box
/// `key`, the accent 45% into line2 while it has the keys, easing over 120 ms; and whether it is still moving (the
/// frame then carries a `motion::tick`).
pub(crate) fn input_frame(t: &Tokens, key: &str, focused: bool) -> (Hsla, bool) {
    let to = if focused {
        crate::theme::mix(t.accent, t.line2, 45.)
    } else {
        t.line2
    };
    crate::motion::colour(&format!("{key}/border"), to)
}

/// A text box in Go's `.filter` frame: 28 high, the well, its border easing to the accent's tint with the keys in it.
pub(crate) fn framed_input(
    t: &Tokens,
    key: &str,
    focused: bool,
    input: gpui_component::input::Input,
) -> gpui::Div {
    let (frame, moving) = input_frame(t, key, focused);
    div()
        .flex()
        .items_center()
        .h(px(28.))
        .px(px(2.))
        .rounded(px(7.))
        .border_1()
        .border_color(frame)
        .bg(t.well)
        .child(crate::motion::tick(moving))
        .child(
            div()
                .flex_1()
                .child(input.appearance(false).text_size(px(ty::SM))),
        )
}

/// Whether the keys are in `input` (for [`input_frame`]).
pub(crate) fn has_keys(
    input: &gpui::Entity<gpui_component::input::InputState>,
    window: &gpui::Window,
    cx: &gpui::App,
) -> bool {
    use gpui::Focusable as _;
    input.read(cx).focus_handle(cx).is_focused(window)
}

/// The selected row's mark: a 2 px accent bar at the row's left edge, over the row's `sel` fill (the design pass of
/// 2026-11-19: a whole `pick` block made the cursor the loudest thing on the page). `inset` keeps it off a rounded
/// row's corners. The row must be `relative`.
pub(crate) fn sel_bar(t: &Tokens, inset: f32) -> gpui::Div {
    div()
        .absolute()
        .left(px(0.))
        .top(px(inset))
        .bottom(px(inset))
        .w(px(2.))
        .when(inset > 0., |d| d.rounded_full())
        .bg(t.accent)
}

/// `.dot` (8px disc) and `.ring` (8px, 2px cool border).
pub(crate) fn dot(color: Hsla) -> impl IntoElement {
    div().size(px(8.)).flex_none().rounded_full().bg(color)
}

/// `.sw`: 34x18, or `.sw.big` 44x24. The knob sits 2px in from the padding box. Only the knob moves when it flips
/// (`left .12s ease-out`, remembered by `id`); the fill and the border change at once, as Go's do.
pub(crate) fn switch(
    t: &Tokens,
    id: &str,
    on: bool,
    big: bool,
    disabled: bool,
) -> impl IntoElement {
    if big {
        switch_drawn(t, id, (on, disabled, false), (44., 24., 18., 23.), 2.5)
    } else {
        switch_drawn(t, id, (on, disabled, false), (34., 18., 12., 18.), 2.)
    }
}

/// A service's switch on a stack's page (a tile, a List row, a Grid cell): the small switch, and when it is off
/// because the service is `asleep`, the track, its border and the knob take the cool colour and a small moon stands
/// in the track's empty end. Off then reads "asleep, wakes on use", not "stopped": a stopped or turned-off service
/// keeps the grey off switch, and on is the plain switch. The stack's own Up switch and the switches in Settings are
/// [`switch`], which never draws the moon.
pub(crate) fn sleep_switch(
    t: &Tokens,
    id: &str,
    on: bool,
    asleep: bool,
    disabled: bool,
) -> impl IntoElement {
    switch_drawn(
        t,
        id,
        (on, disabled, asleep && !on),
        (34., 18., 12., 18.),
        2.,
    )
}

/// The same switch, the small one at `scale`: on a Map card, where the card's state dot was, at the card's zoom.
pub(crate) fn switch_at(
    t: &Tokens,
    id: &str,
    on: bool,
    scale: f32,
    disabled: bool,
) -> impl IntoElement {
    // The knob centred in the track inside its 1 px border, as the small one's is (2 px in at scale 1).
    let k = scale;
    let inset = 3. * k - 1.;
    switch_drawn(
        t,
        id,
        (on, disabled, false),
        (34. * k, 18. * k, 12. * k, 19. * k - 1.),
        inset,
    )
}

/// How far the cool colour goes into the track of a switch that is off because its service is asleep.
const ASLEEP_TRACK: f32 = 24.;

/// The switch itself. `asleep` (only ever with `on` false) is the off of a sleeping service: cool, with a moon.
fn switch_drawn(
    t: &Tokens,
    id: &str,
    (on, disabled, asleep): (bool, bool, bool),
    (width, height, knob, travel): (f32, f32, f32, f32),
    top: f32,
) -> gpui::Div {
    let (bg, border, knob_bg) = if on {
        (t.on, t.on, t.on_knob)
    } else if asleep {
        (
            crate::theme::mix(t.cool, t.track, ASLEEP_TRACK),
            t.cool,
            t.cool,
        )
    } else {
        (t.track, t.dim, t.dim)
    };
    // The moon, the knob's size less a little, in the end of the track the knob is not in, centred in its height.
    let moon = (asleep && !on).then(|| {
        let size = knob - 1.;
        div()
            .absolute()
            .top(px((height - 2. - size) / 2.))
            .right(px(top.min(2.) + 1.))
            .child(icon("icons/moon.svg", size, t.cool))
    });
    let (left, moving) = crate::motion::slide(id, if on { travel } else { top.min(2.) });
    let sw = div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .rounded(px(height / 2.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .child(
            div()
                .absolute()
                .top(px(top))
                .left(px(left))
                .size(px(knob))
                .rounded_full()
                .bg(knob_bg),
        )
        .children(moon)
        .child(crate::motion::tick(moving));
    if disabled { sw.opacity(0.4) } else { sw }
}

/// The key symbols drawn a size up: at a chip's 10 to 12 px they are a letter's height and read as specks beside it.
const KEY_SYMBOLS: [char; 4] = ['↵', '⌫', '⇧', '⌘'];

/// A key's words as drawn, in runs: letters at `size`, the symbols at `size + KEY_GLYPH_UP`, centred on one line.
/// Return is Geist Mono's `↵`, a plain arrow at the letters' weight; its `⏎` is a hollow keycap arrow that blurs at
/// this size.
fn key_runs(text: &str, size: f32) -> Vec<AnyElement> {
    let text = text.replace('⏎', "↵");
    let mut runs: Vec<(bool, String)> = Vec::new();
    for ch in text.chars() {
        let sym = KEY_SYMBOLS.contains(&ch);
        match runs.last_mut() {
            Some((s, run)) if *s == sym => run.push(ch),
            _ => runs.push((sym, ch.to_string())),
        }
    }
    runs.into_iter()
        .map(|(sym, run)| {
            let glyph = if sym { size + ty::KEY_GLYPH_UP } else { size };
            div()
                .flex_none()
                .text_size(px(glyph))
                .child(SharedString::from(run))
                .into_any_element()
        })
        .collect()
}

/// `kbd` in a button or the keys bar: Geist Mono (it draws ↵ ⌫ ⇧ and the arrows itself), `color`, no chrome.
pub(crate) fn kbd_plain(
    text: &str,
    size: f32,
    color: Hsla,
    weight: FontWeight,
) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .mono_face()
        .text_size(px(size))
        .font_weight(weight)
        .text_color(color)
        .children(key_runs(text, size))
}

/// `.keys kbd` / `.pal .foot kbd`: a key as keycaps, one look everywhere.
pub(crate) use crate::keycap::kbd_chip;

/// What a segmented-control cell does when clicked.
pub(crate) type OnClick = crate::kit::Click;

/// A bordered, rounded segmented control; `items` are (child, is_on, click).
pub(crate) fn seg(
    t: &Tokens,
    id: &'static str,
    pad: f32,
    items: Vec<(AnyElement, bool, Option<OnClick>)>,
) -> impl IntoElement {
    let n = items.len();
    div()
        .flex()
        .flex_none()
        .rounded(px(7.))
        .border_1()
        .border_color(t.line2)
        .bg(t.panel)
        .overflow_hidden()
        .children(
            items
                .into_iter()
                .enumerate()
                .map(|(i, (child, on, click))| {
                    let cell = div()
                        .id((id, i))
                        .h(px(28.))
                        .px(px(pad))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(ty::SM))
                        .font_weight(ty::MEDIUM)
                        .child(child);
                    let cell = if on {
                        cell.bg(t.sel).text_color(t.bright)
                    } else {
                        cell.text_color(t.dim)
                    };
                    let cell = if i + 1 < n {
                        cell.border_r_1().border_color(t.line)
                    } else {
                        cell
                    };
                    match click {
                        Some(f) => cell.on_click(f),
                        None => cell,
                    }
                }),
        )
}

/// A fold's chevron (a console's container, a Containers group), turning a quarter as it opens (120 ms; still when
/// motion is reduced).
pub(crate) fn chevron(t: &Tokens, id: &str, open: bool) -> AnyElement {
    let (turn, moving) = crate::motion::slide(&format!("{id}/turn"), if open { 0.25 } else { 0. });
    div()
        .flex()
        .child(crate::motion::tick(moving))
        .child(
            gpui::svg()
                .path("icons/chevron.svg")
                .size(px(10.))
                .text_color(t.dim)
                .with_transformation(gpui::Transformation::rotate(gpui::percentage(turn))),
        )
        .into_any_element()
}

#[cfg(all(test, feature = "capture"))]
mod tip_tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui::{Context, Modifiers, Render, TestAppContext, Window, point};

    use super::{
        InteractiveElement as _, IntoElement, StatefulInteractiveElement as _, Styled as _, div,
        px, tip,
    };

    /// A button with a [`tip`], and how often the tip came up.
    struct Button(Rc<Cell<u32>>);

    impl Render for Button {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let (shown, words) = (self.0.clone(), tip("Keyboard shortcuts"));
            div()
                .id("button")
                .size_full()
                .on_click(|_, _, _| {})
                .tooltip(move |window, cx| {
                    shown.set(shown.get() + 1);
                    words(window, cx)
                })
        }
    }

    /// The pointer comes to a button and presses it within the half second a tip waits: the tip used to come up
    /// over the menu or the dialog that the press had opened (vendor/gpui-pre/PATCHES.md §8).
    #[gpui::test]
    fn a_press_ends_the_wait_for_a_tip(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let shown = Rc::new(Cell::new(0));
        let button = Button(shown.clone());
        let (_, cx) = cx.add_window_view(|_, _| button);
        let rest = |cx: &mut gpui::VisualTestContext| {
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.run_until_parked();
        };
        cx.simulate_mouse_move(point(px(20.), px(20.)), None, Modifiers::none());
        cx.simulate_click(point(px(20.), px(20.)), Modifiers::none());
        rest(cx);
        assert_eq!(shown.get(), 0, "pressed before the tip was due");
        cx.simulate_mouse_move(point(px(30.), px(20.)), None, Modifiers::none());
        rest(cx);
        assert_eq!(shown.get(), 1, "resting there again shows it");
    }
}

#[cfg(test)]
mod tests {
    use super::input_frame;
    use crate::theme::{load, mix};

    #[test]
    fn a_text_box_frame_eases_to_the_accent_tint_with_the_keys() {
        let (_, t) = load(true).unwrap();
        assert_eq!(input_frame(&t, "test/a", false), (t.line2, false));
        let (shown, moving) = input_frame(&t, "test/a", true);
        assert!(moving, "the border eases, it does not switch");
        assert_ne!(shown, mix(t.accent, t.line2, 45.));
        assert_eq!(
            input_frame(&t, "test/b", true).0,
            mix(t.accent, t.line2, 45.)
        );
    }
}
