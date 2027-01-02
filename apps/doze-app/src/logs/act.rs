//! What the logs page does when asked: step through the hits, copy the lines, let go on Esc, the keys it answers,
//! and (for `shot`) a page set up as asked.

use gpui::{Context, Focusable as _, Window, prelude::*};

use super::LogsView;
use crate::actions::{
    CopyShown, FocusFilter, LevelDebug, LevelError, LevelInfo, LevelWarn, LogsEnd, LogsTop,
    NewerRun, NextHit, OlderRun, PrevHit, ToggleClock, ToggleFind, ToggleFollow,
};

impl LogsView {
    /// Steps to the next hit (`back`: the one before), scrolling it into view; while they are still looked for, once
    /// they are found.
    pub(crate) fn step_hit(&mut self, back: bool, cx: &mut Context<Self>) {
        if !self.find {
            return;
        }
        if self.pass.is_some() {
            self.stepping = Some(back);
            return;
        }
        // A full ring may have let the lines at the top go since they were last taken in.
        if self.catch_up(cx) {
            self.settle(cx);
        }
        let from = self.hit.and_then(|h| self.index.hit_at(h));
        if let Some((row, _)) = self.index.next_hit(from.map(|h| h.0), back) {
            self.hit = self.name(row);
            self.follow = false;
            self.scroll
                .scroll_to_item(row, gpui::ScrollStrategy::Center);
            cx.notify();
        }
    }

    /// Copies the picked lines, else the lines shown as Go's page holds them (its window of [`WINDOW`] lines: the newest
    /// while it follows, else from the top of the view), as they read; and says how many (Go `copyShown`).
    pub(crate) fn copy_shown(&mut self, cx: &mut Context<Self>) {
        let window = shown_window(self.index.len(), self.drawn.clone(), self.follow);
        let picked = self.picked;
        let (idx, now, zone, clock) = (&self.index, self.now, self.zone, self.clock);
        let (n, text) = self
            .hub
            .with_logs(&self.key, |r| {
                let range = picked.and_then(|p| idx.span(r, p)).unwrap_or(window);
                let n = range.len();
                let lines: Vec<String> = idx
                    .rows(r, range, now, zone)
                    .iter()
                    .map(|l| l.copied(clock))
                    .collect();
                (n, lines.join("\n"))
            })
            .unwrap_or_default();
        crate::outward::copy(cx, &text);
        if let Some(acts) = crate::act::acts(cx) {
            let what = if n == 1 {
                "1 line".to_owned()
            } else {
                format!("{n} lines")
            };
            acts.update(cx, |a, cx| {
                a.say(format!("copied {what} to the clipboard"), false, cx)
            });
        }
        cx.notify();
    }

    /// Sets the page up as `shot` asks: a level, words in the filter box, find mode (stepped to the first hit).
    #[cfg(feature = "capture")]
    pub(crate) fn stage(
        &mut self,
        level: Option<u8>,
        filter: Option<&str>,
        find: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(l) = level {
            self.level = l.min(3);
        }
        self.find = find;
        if let Some(f) = filter {
            f.clone_into(&mut self.filter_text);
            let input = self.input(window, cx);
            input.update(cx, |i, cx| i.set_value(f.to_owned(), window, cx));
        }
        self.rebuild(cx);
        if find {
            self.step_hit(false, cx);
        }
    }

    /// Shows only the lines with `words` in them (⌘K's "Search api's logs for …").
    pub(crate) fn search(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        words.clone_into(&mut self.filter_text);
        let input = self.input(window, cx);
        input.update(cx, |i, cx| i.set_value(words.to_owned(), window, cx));
        self.rebuild(cx);
    }

    /// Esc: out of the filter box, else the picked lines go; says whether it did either.
    pub(crate) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self
            .input
            .as_ref()
            .is_some_and(|i| i.read(cx).focus_handle(cx).is_focused(window))
        {
            window.focus(&self.focus, cx);
            return true;
        }
        if self.picked.take().is_some() {
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn actions(
        &self,
        d: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        d.on_action(cx.listener(|v, _: &FocusFilter, w, cx| {
            let i = v.input(w, cx);
            i.update(cx, |i, cx| i.focus(w, cx));
        }))
        .on_action(cx.listener(|v, _: &LevelDebug, _, cx| v.set_level(0, cx)))
        .on_action(cx.listener(|v, _: &LevelInfo, _, cx| v.set_level(1, cx)))
        .on_action(cx.listener(|v, _: &LevelWarn, _, cx| v.set_level(2, cx)))
        .on_action(cx.listener(|v, _: &LevelError, _, cx| v.set_level(3, cx)))
        .on_action(cx.listener(|v, _: &CopyShown, _, cx| v.copy_shown(cx)))
        .on_action(cx.listener(|v, _: &ToggleClock, _, cx| {
            v.clock = !v.clock;
            cx.notify();
        }))
        .on_action(cx.listener(|v, _: &ToggleFollow, _, cx| v.set_follow(!v.follow, cx)))
        .on_action(cx.listener(|v, _: &OlderRun, _, cx| v.set_run_back(v.run_back + 1, cx)))
        .on_action(
            cx.listener(|v, _: &NewerRun, _, cx| v.set_run_back(v.run_back.saturating_sub(1), cx)),
        )
        .on_action(cx.listener(|v, _: &ToggleFind, _, cx| {
            v.find = !v.find;
            v.rebuild(cx);
        }))
        .on_action(cx.listener(|v, _: &NextHit, _, cx| v.step_hit(false, cx)))
        .on_action(cx.listener(|v, _: &PrevHit, _, cx| v.step_hit(true, cx)))
        .on_action(cx.listener(|v, _: &LogsTop, _, cx| {
            v.follow = false;
            v.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
            cx.notify();
        }))
        .on_action(cx.listener(|v, _: &LogsEnd, _, cx| v.set_follow(true, cx)))
    }
}

/// How many lines Go's logs page holds at a time (`WINDOW`), and so copies with `c`.
pub(crate) const WINDOW: usize = 200;

/// The rows `c` copies with nothing picked: Go's window, the newest [`WINDOW`] while following, else from
/// 40 rows above the first row drawn; never past the `len` rows shown.
pub(crate) fn shown_window(
    len: usize,
    drawn: std::ops::Range<usize>,
    follow: bool,
) -> std::ops::Range<usize> {
    if follow || drawn.is_empty() {
        len.saturating_sub(WINDOW)..len
    } else {
        // A filter may have left fewer lines since the rows were drawn: the view then goes back to the last of them.
        let first = drawn.start.min(len.saturating_sub(drawn.len()));
        // Go's list asks for its window 40 rows above the first one drawn (vlist.tsx `onNeed(first - 40)`).
        let from = first.saturating_sub(40);
        from..(from + WINDOW).min(len)
    }
}

#[cfg(test)]
mod tests {
    use super::{WINDOW, shown_window};

    /// Go's `c` copies the page's window of lines, not only the rows on screen.
    #[test]
    fn c_copies_go_s_window() {
        assert_eq!(shown_window(50, 10..30, true), 0..50);
        assert_eq!(shown_window(1000, 900..930, true), 800..1000);
        assert_eq!(shown_window(1000, 100..130, false), 60..60 + WINDOW);
        assert_eq!(shown_window(1000, 900..930, false), 860..1000);
        assert_eq!(shown_window(1000, 10..30, false), 0..WINDOW);
        assert_eq!(shown_window(0, 0..0, false), 0..0);
        // Drawn before a filter left 225 lines, then 5.
        assert_eq!(shown_window(225, 8_000..8_030, false), 155..225);
        assert_eq!(shown_window(5, 8_000..8_030, false), 0..5);
    }
}
