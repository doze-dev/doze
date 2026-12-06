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

    /// Whether there is nothing on it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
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
}
