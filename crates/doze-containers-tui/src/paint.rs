//! The view's tones as terminal styles. Without colour (`NO_COLOR`, `--no-color`, a dumb terminal) every tone is
//! plain: each state still has its own mark and word, and the selected row is shown reversed, which is not a
//! colour.

use doze_containers_view::{Line, Tone};
use ratatui_core::style::{Color, Modifier, Style};
use ratatui_core::text::{Line as Drawn, Span};

/// Paints for one terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Paint {
    pub(crate) color: bool,
}

impl Paint {
    /// The style of a tone: the doze CLI's colours.
    pub(crate) fn tone(self, tone: Tone) -> Style {
        if !self.color {
            return Style::new();
        }
        match tone {
            Tone::Good => Style::new().fg(Color::Green),
            Tone::Warn => Style::new().fg(Color::Yellow),
            Tone::Bad => Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
            Tone::Bright => Style::new().add_modifier(Modifier::BOLD),
            Tone::Dim => Style::new().add_modifier(Modifier::DIM),
            Tone::Cool => Style::new().fg(Color::Cyan),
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

    /// A line of the view, span by span.
    pub(crate) fn line(self, l: &Line) -> Drawn<'static> {
        Drawn::from(
            l.0.iter()
                .map(|s| Span::styled(s.text.clone(), self.tone(s.tone)))
                .collect::<Vec<_>>(),
        )
    }
}
