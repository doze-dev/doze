//! The view's tones and the live view's own colours as terminal styles. Without colour (`NO_COLOR`, `--no-color`, a
//! dumb terminal) every style is plain: each state still has its own mark and word, and the selected row is shown
//! reversed, which is not a colour.

use doze_containers_view::{Line, Tone};
use ratatui_core::style::{Color, Modifier, Style};
use ratatui_core::text::{Line as Drawn, Span};

/// What a colour is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ink {
    /// Doze Containers' violet: the pill, the focused panel, the selected row's edge.
    Accent,
    Awake,
    Asleep,
    Waking,
    Fail,
    Warn,
    /// An address or a command: something to copy.
    Cool,
    /// Said quietly.
    Muted,
    /// A panel's edge.
    Line,
    /// The part of a bar that holds nothing any more.
    Ghost,
}

/// Paints for one terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Paint {
    pub(crate) color: bool,
}

impl Paint {
    /// The colour of an ink, from the 256 every terminal has: middle tones, which read on a dark and a light
    /// background alike. Text keeps the terminal's own colour.
    pub(crate) fn ink(self, ink: Ink) -> Style {
        if !self.color {
            return Style::new();
        }
        let n = match ink {
            Ink::Accent => 99,
            Ink::Awake => 35,
            Ink::Asleep => 69,
            Ink::Waking => 178,
            Ink::Fail => 203,
            Ink::Warn => 208,
            Ink::Cool => 37,
            Ink::Muted => 245,
            Ink::Line => 240,
            Ink::Ghost => 60,
        };
        Style::new().fg(Color::Indexed(n))
    }

    /// Words on a filled ground: the name's pill, a key's cap. Both colours are its own, so it reads anywhere.
    pub(crate) fn pill(self) -> Style {
        if !self.color {
            return Style::new().add_modifier(Modifier::BOLD);
        }
        let (fg, bg) = (231, 99);
        Style::new()
            .fg(Color::Indexed(fg))
            .bg(Color::Indexed(bg))
            .add_modifier(Modifier::BOLD)
    }

    /// The style of a tone.
    pub(crate) fn tone(self, tone: Tone) -> Style {
        if !self.color {
            return Style::new();
        }
        match tone {
            Tone::Good => self.ink(Ink::Awake),
            Tone::Warn => self.ink(Ink::Warn),
            Tone::Bad => self.ink(Ink::Fail).add_modifier(Modifier::BOLD),
            Tone::Bright => Style::new().add_modifier(Modifier::BOLD),
            Tone::Dim => self.ink(Ink::Muted),
            Tone::Cool => self.ink(Ink::Cool),
            Tone::Text => Style::new(),
        }
    }

    /// The selected row: a darker band and bright text, or reversed where there is no colour.
    pub(crate) fn selected(self) -> Style {
        if self.color {
            // Its own text colour with its own band: the terminal's text is black on a light theme.
            Style::new()
                .fg(Color::Indexed(255))
                .bg(Color::Indexed(237))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::new().add_modifier(Modifier::REVERSED)
        }
    }

    /// A key in the row of keys.
    pub(crate) fn key(self) -> Style {
        self.ink(Ink::Accent).add_modifier(if self.color {
            Modifier::BOLD
        } else {
            Modifier::empty()
        })
    }

    /// A line of the view, span by span.
    pub(crate) fn line(self, l: &Line) -> Drawn<'static> {
        Drawn::from(
            l.0.iter()
                .map(|s| Span::styled(s.text.clone(), self.tone(s.tone)))
                .collect::<Vec<_>>(),
        )
    }
}
