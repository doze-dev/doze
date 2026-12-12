//! Colours: the sixteen a theme gives, the 240 xterm computes from them, and how a cell's colour is read.

use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

/// A colour as drawn: red, green, blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Colour(pub u8, pub u8, pub u8);

impl Colour {
    /// `self` taken `share` (0 to 1) of the way to `to`.
    #[must_use]
    pub fn toward(self, to: Colour, share: f32) -> Colour {
        let mix = |a: u8, b: u8| {
            let v = f32::from(a) + (f32::from(b) - f32::from(a)) * share.clamp(0., 1.);
            // A value in 0..=255 by construction.
            v.round().clamp(0., 255.) as u8
        };
        Colour(mix(self.0, to.0), mix(self.1, to.1), mix(self.2, to.2))
    }

    /// As `0xRRGGBB`.
    #[must_use]
    pub fn hex(self) -> u32 {
        (u32::from(self.0) << 16) | (u32::from(self.1) << 8) | u32::from(self.2)
    }
}

impl From<Rgb> for Colour {
    fn from(c: Rgb) -> Self {
        Colour(c.r, c.g, c.b)
    }
}

/// The colours a theme gives a terminal: the sixteen ANSI colours (black, red, green, yellow, blue, magenta, cyan,
/// white, then their bright forms), the text, the ground and the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub ansi: [Colour; 16],
    pub fg: Colour,
    pub bg: Colour,
    pub cursor: Colour,
}

impl Default for Palette {
    /// xterm's own, on black.
    fn default() -> Self {
        let ansi = [
            Colour(0, 0, 0),
            Colour(205, 0, 0),
            Colour(0, 205, 0),
            Colour(205, 205, 0),
            Colour(0, 0, 238),
            Colour(205, 0, 205),
            Colour(0, 205, 205),
            Colour(229, 229, 229),
            Colour(127, 127, 127),
            Colour(255, 0, 0),
            Colour(0, 255, 0),
            Colour(255, 255, 0),
            Colour(92, 92, 255),
            Colour(255, 0, 255),
            Colour(0, 255, 255),
            Colour(255, 255, 255),
        ];
        Palette {
            ansi,
            fg: Colour(229, 229, 229),
            bg: Colour(0, 0, 0),
            cursor: Colour(229, 229, 229),
        }
    }
}

/// The 6×6×6 cube's steps.
const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];

impl Palette {
    /// Colour `i` of the 256: the theme's sixteen, xterm's cube (16 to 231), its greys (232 to 255).
    #[must_use]
    pub fn indexed(&self, i: u8) -> Colour {
        match i {
            0..=15 => self.ansi.get(usize::from(i)).copied().unwrap_or(self.fg),
            16..=231 => {
                let n = i - 16;
                let step = |k: u8| CUBE.get(usize::from(k % 6)).copied().unwrap_or(0);
                Colour(step(n / 36), step(n / 6), step(n))
            }
            _ => {
                let g = 8 + (i - 232) * 10;
                Colour(g, g, g)
            }
        }
    }

    /// The colour a program asks about by number (OSC 4, 10, 11, 12): 0 to 255, then text, ground, cursor.
    #[must_use]
    pub fn by_number(&self, n: usize) -> Colour {
        match u8::try_from(n) {
            Ok(i) => self.indexed(i),
            Err(_) => match n {
                257 => self.bg,
                258 => self.cursor,
                _ => self.fg,
            },
        }
    }
}

/// What a cell's colour is, as drawn: what a program set over the theme (OSC 4) first, then the theme. A bold cell
/// in one of the eight normal colours takes its bright form, as most terminals draw it.
pub(crate) fn resolve(c: Color, set: &Colors, p: &Palette, bold: bool) -> Colour {
    let over = |n: usize| -> Option<Colour> { set_colour(set, n) };
    match c {
        Color::Spec(rgb) => rgb.into(),
        Color::Indexed(i) => {
            let i = if bold && i < 8 { i + 8 } else { i };
            over(usize::from(i)).unwrap_or_else(|| p.indexed(i))
        }
        Color::Named(n) => named(n, bold, p, &over),
    }
}

fn set_colour(set: &Colors, n: usize) -> Option<Colour> {
    // Colors holds 269 entries; every number asked here is below that.
    (n < alacritty_terminal::term::color::COUNT)
        .then(|| set[n])
        .flatten()
        .map(Colour::from)
}

fn named(n: NamedColor, bold: bool, p: &Palette, over: &dyn Fn(usize) -> Option<Colour>) -> Colour {
    let number = n as usize;
    match number {
        0..=7 if bold => over(number + 8).unwrap_or_else(|| p.by_number(number + 8)),
        0..=15 => over(number).unwrap_or_else(|| p.by_number(number)),
        256 | 267 => over(256).unwrap_or(p.fg),
        257 => over(257).unwrap_or(p.bg),
        258 => over(258).unwrap_or(p.cursor),
        // The dim forms (259 to 266, and 268): the normal colour toward the ground.
        259..=266 => p.by_number(number - 259).toward(p.bg, 0.35),
        _ => p.fg.toward(p.bg, 0.35),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_256_are_the_theme_then_xterm_s_cube_and_greys() {
        let p = Palette::default();
        assert_eq!(p.indexed(1), Colour(205, 0, 0));
        assert_eq!(p.indexed(16), Colour(0, 0, 0));
        assert_eq!(p.indexed(21), Colour(0, 0, 255));
        assert_eq!(p.indexed(196), Colour(255, 0, 0));
        assert_eq!(p.indexed(231), Colour(255, 255, 255));
        assert_eq!(p.indexed(232), Colour(8, 8, 8));
        assert_eq!(p.indexed(255), Colour(238, 238, 238));
        assert_eq!(p.by_number(256), p.fg);
        assert_eq!(p.by_number(257), p.bg);
        assert_eq!(p.by_number(258), p.cursor);
    }

    #[test]
    fn bold_takes_the_bright_form_and_a_program_s_colour_wins() {
        let p = Palette::default();
        let mut set = Colors::default();
        assert_eq!(
            resolve(Color::Named(NamedColor::Red), &set, &p, true),
            p.ansi[9]
        );
        assert_eq!(resolve(Color::Indexed(2), &set, &p, true), p.ansi[10]);
        assert_eq!(resolve(Color::Indexed(100), &set, &p, true), p.indexed(100));
        set[1] = Some(Rgb { r: 1, g: 2, b: 3 });
        assert_eq!(
            resolve(Color::Named(NamedColor::Red), &set, &p, false),
            Colour(1, 2, 3)
        );
        assert_eq!(
            resolve(Color::Spec(Rgb { r: 9, g: 8, b: 7 }), &set, &p, false),
            Colour(9, 8, 7)
        );
        assert_eq!(
            resolve(Color::Named(NamedColor::Foreground), &set, &p, false),
            p.fg
        );
        assert_eq!(
            resolve(Color::Named(NamedColor::Background), &set, &p, false),
            p.bg
        );
        assert_eq!(
            Colour(0, 0, 0).toward(Colour(200, 100, 10), 0.5),
            Colour(100, 50, 5)
        );
        assert_eq!(Colour(1, 2, 3).hex(), 0x010203);
    }
}
