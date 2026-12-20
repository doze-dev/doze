//! Colour, and only on a terminal: off when the stream is piped, under `NO_COLOR` and under `--no-color`. The words
//! are the same either way; each of the view's tones has one colour, the live view's.
#![cfg_attr(not(unix), allow(dead_code))]

use doze_containers_view::{Line, Tone};
use std::borrow::Cow;

fn sgr(tone: Tone) -> Option<&'static str> {
    match tone {
        Tone::Good => Some("38;5;35"),
        Tone::Warn => Some("38;5;208"),
        Tone::Bad => Some("1;38;5;203"),
        Tone::Bright => Some("1"),
        Tone::Dim => Some("38;5;245"),
        Tone::Cool => Some("38;5;37"),
        Tone::Text => None,
    }
}

/// Paints text for one stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Paint {
    pub(crate) color: bool,
    /// The terminal's columns, when the output goes to one: a table is made to fit them.
    pub(crate) width: Option<usize>,
}

impl Paint {
    pub(crate) fn new(color: bool) -> Paint {
        Paint { color, width: None }
    }

    /// The same, for a window `width` columns wide.
    pub(crate) fn fitted(self, width: Option<usize>) -> Paint {
        Paint { width, ..self }
    }

    /// `text` in `tone`, or `text` itself without colour.
    pub(crate) fn tone<'a>(self, tone: Tone, text: &'a str) -> Cow<'a, str> {
        match sgr(tone) {
            Some(code) if self.color && !text.is_empty() => {
                Cow::Owned(format!("\x1b[{code}m{text}\x1b[0m"))
            }
            _ => Cow::Borrowed(text),
        }
    }

    /// A product's name on its colour; the name alone without colour.
    pub(crate) fn pill(self, text: &str) -> String {
        if self.color {
            format!("\x1b[1;38;5;231;48;5;99m {text} \x1b[0m")
        } else {
            text.to_owned()
        }
    }

    pub(crate) fn fail<'a>(self, t: &'a str) -> Cow<'a, str> {
        self.tone(Tone::Bad, t)
    }
    pub(crate) fn warn<'a>(self, t: &'a str) -> Cow<'a, str> {
        self.tone(Tone::Warn, t)
    }
    pub(crate) fn bold<'a>(self, t: &'a str) -> Cow<'a, str> {
        self.tone(Tone::Bright, t)
    }
    pub(crate) fn dim<'a>(self, t: &'a str) -> Cow<'a, str> {
        self.tone(Tone::Dim, t)
    }
    pub(crate) fn cmd<'a>(self, t: &'a str) -> Cow<'a, str> {
        self.tone(Tone::Cool, t)
    }

    /// A line, each span in its tone.
    pub(crate) fn line(self, l: &Line) -> String {
        l.0.iter().map(|s| self.tone(s.tone, &s.text)).collect()
    }

    /// Lines, each after two spaces and ended.
    pub(crate) fn block(self, lines: &[Line]) -> String {
        lines
            .iter()
            .map(|l| format!("  {}\n", self.line(l)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_painted_span_by_span_and_plain_without_colour() {
        let l = Line::of("engine ").good("●").dim(" asleep");
        assert_eq!(Paint::new(false).line(&l), "engine ● asleep");
        assert_eq!(
            Paint::new(true).line(&l),
            "engine \x1b[38;5;35m●\x1b[0m\x1b[38;5;245m asleep\x1b[0m"
        );
        assert_eq!(Paint::new(true).block(&[Line::of("x")]), "  x\n");
    }
}
