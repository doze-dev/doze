//! Home as drawn (direction A, "Pulse"). Calm: the head, the four tiles, then the stacks beside Needs you and Recent
//! (one column under it when the window is narrow). Something needs you: the items lead under the head, the tiles
//! shrink to one line each, and the stacks follow. The first run is a page of its own (`empty`). The Containers tab
//! is the Containers screen itself, with nothing over it.
//!
//! The keys: ↑ ↓ choose a card and ⏎ opens it. Acting on a stack is ⌘K's and the stack page's.

use doze_desk::containers::doors::Door;
use doze_desk::pulse::Empty;
use gpui::{Context, IntoElement, Render, Window, div, prelude::*, px};

use super::{LibraryView, cards, empty, head, needs, recent, tiles};
use crate::actions::{MoveDown, MoveUp, OpenStack};
use crate::theme::{Tokens, tokens, ty};

/// Wider than this, the stacks and the side column sit side by side.
const TWO_COLUMNS: f32 = 1080.;
/// The page's sides.
pub(super) const SIDE: f32 = 40.;

/// A tile's or a card's frame.
pub(super) fn frame(t: &Tokens) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(12.))
        .border_1()
        .border_color(t.line)
        .bg(t.panel)
}

/// A section's heading, with a dim note at its right.
pub(super) fn heading(t: &Tokens, text: &'static str, note: &str) -> gpui::Div {
    div()
        .flex()
        .items_baseline()
        .justify_between()
        .gap(px(12.))
        .whitespace_nowrap()
        .child(
            div()
                .text_size(px(ty::MD_UP))
                .font_weight(ty::SEMIBOLD)
                .text_color(t.bright)
                .child(text),
        )
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .text_color(t.dim)
                .child(crate::kit::s(note)),
        )
}

impl LibraryView {
    /// Under the head and the tiles: the stacks, and beside or under them Needs you and Recent.
    fn body(&self, t: &Tokens, wide: bool, cx: &mut Context<Self>) -> gpui::Div {
        let calm = self.pulse.needs.is_empty();
        let main = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .flex_1()
            .min_w_0()
            .child(cards::section(t, self, cx));
        let mut side = div().flex().flex_col().gap(px(20.)).min_w_0();
        if calm {
            side = side.child(needs::calm(t, &self.pulse.checks));
        }
        side = side.child(recent::list(t, &self.pulse.recent, self.pulse.recent_none));
        let side = if wide {
            side.w(px(380.)).flex_none()
        } else {
            side
        };
        // Stacked when narrow, each as wide as the page (the cards line up with the tiles' right edge).
        div()
            .flex()
            .when(wide, |d| d.items_start())
            .when(!wide, |d| d.flex_col().items_stretch())
            .gap(px(28.))
            .px(px(SIDE))
            .pt(px(28.))
            .pb(px(40.))
            .child(main)
            .child(side)
    }

    fn pulse_page(&mut self, t: &Tokens, width: f32, cx: &mut Context<Self>) -> gpui::Div {
        let wide = width > TWO_COLUMNS;
        let needs = !self.pulse.needs.is_empty();
        let mut col = div()
            .id("home-scroll")
            .debug_selector(|| "home-stacks".into())
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .child(head::head(t, self, cx));
        if needs {
            col = col
                .child(needs::lead(t, &self.pulse.needs, cx))
                .child(tiles::compact(t, &self.pulse.tiles, width));
        } else {
            col = col.child(tiles::tiles(t, &self.pulse.tiles, width, cx));
        }
        if self.pulse.empty == Some(Empty::ContainersOnly) {
            col = col.child(empty::no_stack(t, self, wide, cx));
        } else {
            col = col.child(self.body(t, wide, cx));
        }
        div().flex().flex_col().size_full().child(col)
    }
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        if let (Door::Containers, Some(c)) = (self.door, self.containers.clone()) {
            return div().flex().size_full().child(c).into_any_element();
        }
        let width = f32::from(window.viewport_size().width);
        let wide = width > TWO_COLUMNS;
        let page = if self.pulse.empty == Some(Empty::FirstRun) {
            empty::first_run(&t, self, wide, cx)
        } else {
            self.pulse_page(&t, width, cx).into_any_element()
        };
        div()
            .key_context("Library")
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .on_action(cx.listener(|this, _: &MoveUp, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &MoveDown, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &OpenStack, _, cx| this.open_selected(cx)))
            .child(page)
            .into_any_element()
    }
}

/// A tone of the words, as a colour.
pub(crate) fn ink(t: &Tokens, tone: doze_display::Tone) -> gpui::Hsla {
    use doze_display::Tone;
    match tone {
        Tone::Good => t.good,
        Tone::Warn => t.warn,
        Tone::Cool => t.cool,
        Tone::Bad => t.bad,
        Tone::Dim => t.dim,
        Tone::Text => t.text,
        Tone::Bright => t.bright,
    }
}
