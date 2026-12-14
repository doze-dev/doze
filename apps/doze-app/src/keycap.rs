//! A key drawn as a keycap, the one look every key chip in the app has (the help sheet, ⌘K's and Needs you's feet, a
//! page's keys bar, a console's actions). One cap per key: `⇧⌘S` is three caps, ⇧ ⌘ S, set a hair apart; a range
//! (`1–9`) is one cap; alternatives are joined by a dim "or". A cap is at least square, its glyph centred in Geist
//! medium, on a surface a step off the page with a hairline border and a darker bottom edge, so it reads as a key and
//! not as a code tag.

use gpui::{AnyElement, BoxShadow, IntoElement, SharedString, Window, div, point, prelude::*, px};

use crate::theme::{Tokens, alpha, ty};
use crate::widgets::{MONO_FAMILY, UI_FAMILY};

/// The modifiers: each is a cap of its own.
const MODIFIERS: [char; 4] = ['⌃', '⌥', '⇧', '⌘'];
/// The arrows: written together (`↑↓`), each is a cap of its own.
const ARROWS: [char; 4] = ['↑', '↓', '←', '→'];
/// Caps in one combo sit this far apart.
const CAP_GAP: f32 = 3.;
/// A word cap's (`esc`, `space`, `1–9`) room on each side of its word.
const WORD_PAD: f32 = 5.;
/// The room on each side of a dim "or" between alternatives.
const OR_GAP: f32 = 6.;
/// A cap's border, top and bottom (or left and right).
const BORDERS: f32 = 2.;

/// The caps a key, as the app writes it, is drawn as: each modifier and each arrow its own cap, the rest one cap
/// (`esc`, `S`, `1–9`); keys written apart (`j k`) are caps apart. `⏎` is drawn `↵`, a plain arrow.
pub(crate) fn caps(key: &str) -> Vec<String> {
    let key = key.replace('⏎', "↵");
    let mut out = Vec::new();
    for part in key.split_whitespace() {
        let rest = part.trim_start_matches(MODIFIERS);
        out.extend(
            part.chars()
                .take_while(|c| MODIFIERS.contains(c))
                .map(String::from),
        );
        if rest.chars().all(|c| ARROWS.contains(&c)) {
            out.extend(rest.chars().map(String::from));
        } else {
            out.push(rest.to_owned());
        }
    }
    out
}

/// A cap's height for a glyph `size` (11 px draws a 20 px cap); a cap is never narrower than it is tall.
pub(crate) fn height(size: f32) -> f32 {
    size + ty::KEYCAP_UP
}

/// How much bigger than the letters a symbol is set so it looks as big as they do: ⌘ ⌥ ⌃ (which neither Geist face
/// has) come from the system's face, and ⇧ ↵ ⌫ are drawn small for a letter's height. The arrows need nothing.
fn optical(c: char) -> f32 {
    match c {
        '⌘' | '⌥' | '⌃' | '⇧' => ty::KEYCAP_MOD_UP,
        '↵' | '⌫' => ty::KEYCAP_SYM_UP,
        _ => 0.,
    }
}

/// A cap's face: Geist, but Geist Mono for ⌫ (Geist has none) and for digits, whose 0 is slashed where Geist's is
/// round and reads as the letter O (⌘0 Home beside ⌘O Open folder...).
fn face(glyph: &str) -> &'static str {
    if glyph == "⌫" || glyph.chars().any(|c| c.is_ascii_digit()) {
        MONO_FAMILY
    } else {
        UI_FAMILY
    }
}

/// One cap: `glyph` centred on the cap's surface.
fn cap(t: &Tokens, glyph: &str, size: f32) -> AnyElement {
    let h = height(size);
    let one = glyph.chars().count() == 1;
    let up = glyph.chars().next().map_or(0., optical);
    // A step off the page: up from a dark one, down from a light one; the edge under it a step darker again.
    let (fill, edge) = if t.dark {
        (t.track, alpha(gpui::black(), 0.6))
    } else {
        (t.bg, alpha(t.dim, 0.45))
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(h))
        .min_w(px(h))
        .when(!one, |d| d.px(px(WORD_PAD)))
        .rounded(px(5.))
        .border_1()
        .border_color(t.line2)
        .bg(fill)
        // The bottom edge: 1 px under the cap, darker than its border, so it reads as a key.
        .shadow(vec![BoxShadow {
            color: edge,
            offset: point(px(0.), px(1.)),
            blur_radius: px(0.),
            spread_radius: px(0.),
            inset: false,
        }])
        .font_family(face(glyph))
        .font_weight(ty::MEDIUM)
        .text_size(px(size + up))
        .line_height(px(h - BORDERS))
        .text_color(t.bright)
        .whitespace_nowrap()
        .child(SharedString::from(glyph.to_owned()))
        .into_any_element()
}

/// A key as keycaps: `⇧⌘S` as ⇧ ⌘ S, a hair apart.
pub(crate) fn kbd_chip(t: &Tokens, key: &str, size: f32) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(CAP_GAP))
        .children(caps(key).iter().map(|c| cap(t, c, size)))
}

/// Keys that each do the same thing, joined by a dim "or": ⌘ L or L.
pub(crate) fn alternatives(t: &Tokens, keys: &[String], size: f32) -> impl IntoElement {
    let mut d = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(OR_GAP))
        .whitespace_nowrap();
    for (i, k) in keys.iter().enumerate() {
        if i > 0 {
            d = d.child(or(t, size));
        }
        d = d.child(kbd_chip(t, k, size));
    }
    d
}

/// The dim word between alternatives.
fn or(t: &Tokens, size: f32) -> impl IntoElement {
    div()
        .flex_none()
        .font_family(UI_FAMILY)
        .font_weight(ty::REGULAR)
        .text_size(px(size))
        .text_color(t.dim)
        .child("or")
}

/// How wide [`alternatives`] draws `keys` at `size`, measured with the window's own text system, so a column of
/// keys can be set exactly as wide as its widest line.
pub(crate) fn width(window: &Window, keys: &[String], size: f32) -> f32 {
    let measure = |s: &str, weight| {
        let font = gpui::Font {
            weight,
            ..gpui::font(face(s))
        };
        let run = gpui::TextRun {
            len: s.len(),
            font,
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(
            window
                .text_system()
                .layout_line(s, px(size), &[run], None)
                .width,
        )
    };
    let h = height(size);
    let mut w = 0.;
    for (i, k) in keys.iter().enumerate() {
        if i > 0 {
            w += measure("or", ty::REGULAR) + 2. * OR_GAP;
        }
        let cs = caps(k);
        w += CAP_GAP * cs.len().saturating_sub(1) as f32;
        for c in &cs {
            w += if c.chars().count() == 1 {
                h
            } else {
                // The word, its room each side and the border's two hairlines; never under square.
                (measure(c, ty::MEDIUM) + 2. * WORD_PAD + BORDERS).max(h)
            };
        }
    }
    w.ceil()
}

#[cfg(test)]
mod tests {
    use super::caps;

    #[test]
    fn a_key_is_a_cap_per_key() {
        assert_eq!(caps("⇧⌘S"), ["⇧", "⌘", "S"]);
        assert_eq!(caps("⌘1–9"), ["⌘", "1–9"]);
        assert_eq!(caps("1–4"), ["1–4"]);
        assert_eq!(caps("↑↓←→"), ["↑", "↓", "←", "→"]);
        assert_eq!(caps("j k"), ["j", "k"]);
        assert_eq!(caps("h j k l"), ["h", "j", "k", "l"]);
        assert_eq!(caps("esc"), ["esc"]);
        assert_eq!(caps("⏎"), ["↵"]);
        assert_eq!(caps("⌘["), ["⌘", "["]);
        assert_eq!(caps("⌘↑"), ["⌘", "↑"]);
    }
}
