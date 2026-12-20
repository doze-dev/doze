//! Text with its tones and nothing else: a surface paints each [`Tone`] in its own way (ANSI in a terminal, a
//! style in the terminal UI, a colour token in the app), or not at all.

use doze_display::Tone;

/// A run of text in one tone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// The class it is drawn in.
    pub tone: Tone,
    /// The text.
    pub text: String,
}

/// One line: spans in order. Its words are the same with and without their tones.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Line(pub Vec<Span>);

impl Line {
    /// An empty line.
    #[must_use]
    pub fn new() -> Line {
        Line(Vec::new())
    }

    /// A line of ordinary text.
    #[must_use]
    pub fn of(text: impl Into<String>) -> Line {
        Line::new().text(text)
    }

    /// The line with `text` added in `tone` (nothing is added for empty text).
    #[must_use]
    pub fn span(mut self, tone: Tone, text: impl Into<String>) -> Line {
        let text = text.into();
        if !text.is_empty() {
            self.0.push(Span { tone, text });
        }
        self
    }

    /// Ordinary text.
    #[must_use]
    pub fn text(self, text: impl Into<String>) -> Line {
        self.span(Tone::Text, text)
    }

    /// Secondary detail.
    #[must_use]
    pub fn dim(self, text: impl Into<String>) -> Line {
        self.span(Tone::Dim, text)
    }

    /// Something the reader can type, or something on its way.
    #[must_use]
    pub fn cool(self, text: impl Into<String>) -> Line {
        self.span(Tone::Cool, text)
    }

    /// Well.
    #[must_use]
    pub fn good(self, text: impl Into<String>) -> Line {
        self.span(Tone::Good, text)
    }

    /// The point of the line: a name, a figure.
    #[must_use]
    pub fn bright(self, text: impl Into<String>) -> Line {
        self.span(Tone::Bright, text)
    }

    /// The line with every span of `other` after it.
    #[must_use]
    pub fn then(mut self, other: Line) -> Line {
        self.0.extend(other.0);
        self
    }

    /// The words alone.
    #[must_use]
    pub fn plain(&self) -> String {
        self.0.iter().map(|s| s.text.as_str()).collect()
    }

    /// The columns it takes, near enough for names and figures: its characters.
    #[must_use]
    pub fn width(&self) -> usize {
        self.0.iter().map(|s| s.text.chars().count()).sum()
    }

    /// The line in at most `width` columns: what does not fit goes, and `…` says so.
    #[must_use]
    pub fn cut(self, width: usize) -> Line {
        if self.width() <= width {
            return self;
        }
        let mut room = width.saturating_sub(1);
        let mut out = Line::new();
        for s in self.0 {
            let kept: String = s.text.chars().take(room).collect();
            let whole = kept.chars().count() == s.text.chars().count();
            room -= kept.chars().count();
            out = out.span(s.tone, kept);
            if !whole {
                return out.span(s.tone, "…");
            }
        }
        out
    }

    /// The line over as many lines of `width` columns as its words need, each word in its tone; a word longer than
    /// a line (a path to copy) stays whole.
    #[must_use]
    pub fn wrap(&self, width: usize) -> Vec<Line> {
        let mut lines = vec![Line::new()];
        for span in &self.0 {
            for word in span.text.split_inclusive(' ') {
                let used = lines.last().map_or(0, Line::width);
                if used > 0 && used + word.trim_end().chars().count() > width {
                    lines.push(Line::new());
                }
                let Some(line) = lines.last_mut() else {
                    continue;
                };
                // Words of one tone stay one run: a terminal is not told the colour again at each.
                match line.0.last_mut() {
                    Some(run) if run.tone == span.tone => run.text.push_str(word),
                    _ => *line = std::mem::take(line).span(span.tone, word),
                }
            }
        }
        lines.into_iter().map(Line::trim_end).collect()
    }

    /// The line without the spaces at its end.
    #[must_use]
    pub fn trim_end(mut self) -> Line {
        while let Some(mut last) = self.0.pop() {
            last.text.truncate(last.text.trim_end().len());
            if !last.text.is_empty() {
                self.0.push(last);
                break;
            }
        }
        self
    }

    /// Whether there is nothing on it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// `text` in at most `width` columns, both its ends kept (`payments-rec…nt-service`): a name's start says what it
/// is and its end which one.
#[must_use]
pub fn middle(text: &str, width: usize) -> String {
    let len = text.chars().count();
    if len <= width {
        return text.to_owned();
    }
    let kept = width.saturating_sub(1);
    let tail = kept / 2;
    let head: String = text.chars().take(kept - tail).collect();
    let end: String = text.chars().skip(len - tail).collect();
    format!("{head}…{end}")
}

/// A mark before a name: the glyph and the tone it is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    /// `●`, `·`, `◌`, `◐`, `○`, `✗`, `✓`, `!`.
    pub glyph: &'static str,
    /// Its tone.
    pub tone: Tone,
}

impl Mark {
    /// Done, verified.
    pub const TICK: Mark = Mark {
        glyph: "✓",
        tone: Tone::Good,
    };
    /// Something to look at that is not a failure.
    pub const BANG: Mark = Mark {
        glyph: "!",
        tone: Tone::Warn,
    };
    /// A failure.
    pub const CROSS: Mark = Mark {
        glyph: "✗",
        tone: Tone::Bad,
    };
    /// Not looked at.
    pub const DOT: Mark = Mark {
        glyph: "·",
        tone: Tone::Dim,
    };

    /// The mark as a line's first span.
    #[must_use]
    pub fn line(self) -> Line {
        Line::new().span(self.tone, self.glyph)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_reads_the_same_without_its_tones() {
        let l = Line::of("engine ")
            .good("●")
            .text(" awake")
            .dim("")
            .dim(" (warm)");
        assert_eq!(l.plain(), "engine ● awake (warm)");
        assert_eq!(l.0.len(), 4, "empty spans are not kept");
        assert_eq!(l.width(), 21);
        assert_eq!(Mark::TICK.line().plain(), "✓");
    }

    #[test]
    fn what_does_not_fit_is_cut_said_from_both_ends_or_wrapped() {
        let l = Line::of("held ").dim("while asleep");
        assert_eq!(l.clone().cut(17).plain(), "held while asleep");
        assert_eq!(l.clone().cut(9).plain(), "held whi…");
        assert_eq!(middle("payments-nightly-service", 13), "paymen…ervice");
        assert_eq!(middle("db", 13), "db");
        let said: Vec<String> = l.wrap(11).iter().map(Line::plain).collect();
        assert_eq!(said, ["held while", "asleep"]);
        let path: Vec<String> = Line::of("at /a/long/path")
            .wrap(6)
            .iter()
            .map(Line::plain)
            .collect();
        assert_eq!(path, ["at", "/a/long/path"]);
    }
}
