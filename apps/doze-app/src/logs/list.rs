//! The lines, virtualised: a uniform list of 24px rows, of which only those in view are built, each read from the
//! ring as it is drawn. Drawn as the Logs board draws them: the time, the instance in its own colour on the merged
//! page, the level tag, the text with the filter's matches marked. Scrolling up pauses; back at the end it follows.

use std::ops::Range;

use doze_desk::page::filter::Filter;
use doze_desk::page::logread::LineName;
use doze_desk::page::logs::Line;
use gpui::{
    AnyElement, Context, HighlightStyle, IntoElement, MouseButton, MouseDownEvent, ScrollEvent,
    SharedString, StyledText, div, prelude::*, px, uniform_list,
};

use super::LogsView;
use super::pass::Read;
use crate::instance::ui::{self, text};
use crate::theme::{Tokens, ty};
use crate::widgets::Mono as _;

/// A row's height.
pub(crate) const ROW: f32 = 24.;

/// The most of a line that is drawn, in characters. A row is one line, cut where the window ends, and no window is this
/// wide; a line of 100 KB handed over whole cost a frame a millisecond. Copy and the filter have all of it.
const DRAWN: usize = 2_000;

/// What is drawn of a line.
fn drawn(line: &str) -> &str {
    if line.len() <= DRAWN {
        return line;
    }
    let end = line
        .char_indices()
        .nth(DRAWN)
        .map_or(line.len(), |(i, _)| i);
    line.get(..end).unwrap_or(line)
}

/// What is said where no line is shown, by what chose the lines: a question asked since is not answered yet.
pub(crate) fn nothing(v: &LogsView) -> &'static str {
    let by = v.index.query();
    match v.read {
        Read::Not | Read::Soon(_) => "",
        Read::Slow => "reading…",
        Read::Done if by.filter == Filter::None && by.level <= 1 => {
            "nothing yet · lines appear here as they are printed"
        }
        Read::Done => "no line matches · fewer filters show more",
    }
}

pub(crate) fn list(t: &Tokens, v: &mut LogsView, cx: &mut Context<LogsView>) -> AnyElement {
    let n = v.index.len();
    if n == 0 {
        let said = nothing(v);
        return div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .text_size(px(ty::SM))
            .text_color(t.dim)
            .child(said)
            .into_any_element();
    }
    let t = *t;
    let rows = uniform_list(
        "log-lines",
        n,
        cx.processor(move |v: &mut LogsView, range: Range<usize>, _, cx| v.rows(&t, range, cx)),
    )
    .track_scroll(&v.scroll)
    .flex_1()
    .py(px(4.));
    div()
        .id("log-dock")
        .overflow_hidden()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .mono_face()
        .text_size(px(ty::SM))
        .on_scroll(cx.listener(|v, e: &ScrollEvent, window, cx| v.wheel(e, window, cx)))
        .child(rows)
        .into_any_element()
}

impl LogsView {
    /// The rows `range`, read from the ring now.
    fn rows(&mut self, t: &Tokens, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.drawn = range.clone();
        let (idx, now, zone) = (&self.index, self.now, self.zone);
        let (lines, picked) = self
            .hub
            .with_logs(&self.key, |r| {
                let picked = self.picked.and_then(|p| idx.span(r, p));
                (idx.rows(r, range.clone(), now, zone), picked)
            })
            .unwrap_or_default();
        let hit = self.hit.and_then(|h| idx.hit_at(h));
        lines
            .into_iter()
            .zip(range)
            .map(|(l, row)| {
                let on = picked.as_ref().is_some_and(|p| p.contains(&row));
                let current = hit.is_some_and(|(h, _)| h == row);
                self.row(t, &l, row, on || current, cx)
            })
            .collect()
    }

    /// One line's row: the time, the instance on the merged page, the level tag, the text.
    fn row(
        &self,
        t: &Tokens,
        l: &Line,
        row: usize,
        on: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let merged = self.instance.is_empty();
        let when = if self.clock { &l.time } else { &l.rel };
        let who = self.who(t, l);
        let body = self.body(t, l);
        div()
            .id(("line", row))
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(ROW))
            .px(px(12.))
            .whitespace_nowrap()
            .overflow_hidden()
            .when(on, |d| d.bg(t.pick))
            .hover(|s| s.bg(t.sel))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, _, cx| v.pick(row, e.modifiers.shift, cx)),
            )
            .child(
                div()
                    .w(px(62.))
                    .flex_none()
                    .text_color(t.dim)
                    .child(text(when)),
            )
            .when(merged, |d| {
                d.child(
                    div()
                        .w(px(104.))
                        .flex_none()
                        .overflow_hidden()
                        .text_ellipsis()
                        .font_weight(ty::MEDIUM)
                        .text_color(who)
                        .child(text(&l.instance)),
                )
            })
            .child(
                div()
                    .w(px(34.))
                    .flex_none()
                    .text_size(px(ty::XS))
                    .font_weight(ty::SEMIBOLD)
                    .text_color(ui::ink(t, l.level_ink()))
                    .child(text(l.level)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(ui::ink(t, l.ink()))
                    .child(body),
            )
            .into_any_element()
    }

    /// The colour of the instance a line came from: doze's own lines in dim, the others their category: the ramp, then the ink, round
    /// again (never a status hue, so a name does not read as awake or failing; no `dim`, which reads as switched off).
    fn who(&self, t: &Tokens, l: &Line) -> gpui::Hsla {
        let [c1, c2, c3, c4] = t.cat;
        let hue = [c1, c2, c3, c4, t.text];
        if l.doze {
            t.dim
        } else {
            hue.get(self.index.hue(&l.instance) % hue.len())
                .copied()
                .unwrap_or(t.text)
        }
    }

    /// A line's text, with the filter's matches marked.
    fn body(&self, t: &Tokens, l: &Line) -> AnyElement {
        let (shown, filter) = (drawn(&l.text), &self.index.query().filter);
        // Looked for in the whole line, as the filter does: the cut is no end that a pattern could match.
        let cut = |r: Range<usize>| r.start..r.end.min(shown.len());
        let spans: Vec<_> = filter
            .spans(&l.text)
            .into_iter()
            .map(cut)
            .filter(|r| r.start < r.end)
            .collect();
        if spans.is_empty() {
            text(shown).into_any_element()
        } else {
            let hl = HighlightStyle {
                background_color: Some(t.warn),
                color: Some(t.ink),
                ..HighlightStyle::default()
            };
            StyledText::new(SharedString::from(shown.to_owned()))
                .with_highlights(spans.into_iter().map(|r| (r, hl)))
                .into_any_element()
        }
    }

    /// Which line row `row` shows.
    pub(super) fn name(&self, row: usize) -> Option<LineName> {
        self.hub
            .with_logs(&self.key, |r| self.index.name(r, row))
            .flatten()
    }

    /// A click picks a line; a shift-click picks the lines from the last one picked.
    pub(crate) fn pick(&mut self, row: usize, extend: bool, cx: &mut Context<Self>) {
        let Some(a) = self.name(row) else {
            return;
        };
        self.picked = match (self.picked, extend) {
            (Some((first, _)), true) => Some((first, a)),
            (Some((x, y)), false) if x == a && y == a => None,
            _ => Some((a, a)),
        };
        cx.notify();
    }

    /// Scrolling up pauses; reaching the end again follows.
    fn wheel(&mut self, e: &ScrollEvent, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let dy = f32::from(e.delta.pixel_delta(px(ROW)).y);
        if dy > 0.0 {
            if self.follow {
                self.follow = false;
                cx.notify();
            }
            return;
        }
        cx.on_next_frame(window, |v, _, cx| {
            if !v.follow && v.scroll.is_scrolled_to_end() == Some(true) {
                v.follow = true;
                cx.notify();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{DRAWN, drawn};

    #[test]
    fn a_very_long_line_is_cut_between_characters() {
        for c in ["a", "é", "日", "🦇"] {
            let fits = c.repeat(DRAWN);
            assert_eq!(drawn(&fits), fits);
            assert_eq!(drawn(&format!("{fits}{c}")), fits);
            assert_eq!(drawn(&c.repeat(40)), c.repeat(40));
        }
        assert_eq!(drawn(""), "");
    }
}
