//! The type: every size, line height and weight the app draws text in, from the Go app's page (`tokens.css` and
//! `shell.css`). Nothing else in the app names a raw size or weight; `tests::no_raw_type` holds it to that.
//!
//! The faces are Geist and Geist Mono (assets.rs), drawn as WebKit draws them under `-webkit-font-smoothing:
//! antialiased`, which the Go page sets: grayscale coverage, no Core Graphics smoothing (vendor/gpui-pre-apple
//! PATCHES.md §2).

use gpui::FontWeight;

// ── sizes, px ── `--text-*` where Go has a token, else the literal its rule uses.

/// `.tag` (NEW, last time).
pub(crate) const TAG: f32 = 9.;
/// Small mono keys in ⌘K's and Needs you's chips, `.lang`, `.box`.
pub(crate) const MICRO: f32 = 10.;
/// The Map's region counts (the board draws them at 10.5).
pub(crate) const COUNT: f32 = 10.5;
/// `--text-xs`: uppercase headings, small keys, ages.
pub(crate) const XS: f32 = 11.;
/// Notes, mono errors, Needs you's lines.
pub(crate) const XS_UP: f32 = 11.5;
/// `--text-sm`: buttons, pills, mono values, captions, the keys bar.
pub(crate) const SM: f32 = 12.;
/// Tile feet, the grid, ⌘K's rows, help's rows.
pub(crate) const SM_UP: f32 = 12.5;
/// `--text-base`: the page's body.
pub(crate) const BASE: f32 = 13.;
/// The grid's row names.
pub(crate) const BASE_UP: f32 = 13.5;
/// `--text-md`: row and tile names.
pub(crate) const MD: f32 = 14.;
/// Inspector and card titles, ⌘K's box.
pub(crate) const MD_UP: f32 = 15.;
/// `--text-lg`: dialog titles.
pub(crate) const LG: f32 = 16.;
/// The empty page's heading, Needs you's calm ring.
pub(crate) const LG_UP: f32 = 18.;
/// `--text-xl`: a page's heading.
pub(crate) const XL: f32 = 20.;
/// `--text-figure`: big numbers.
pub(crate) const FIGURE: f32 = 22.;
/// Home's tiles: their one figure.
pub(crate) const STAT: f32 = 28.;
/// Home's first run: the promise.
pub(crate) const HERO: f32 = 34.;

// ── line heights, px ──

pub(crate) const LH_13: f32 = 13.;
pub(crate) const LH_14: f32 = 14.;
pub(crate) const LH_15: f32 = 15.;
pub(crate) const LH_16: f32 = 16.;
pub(crate) const LH_17: f32 = 17.;
pub(crate) const LH_18: f32 = 18.;
pub(crate) const LH_19: f32 = 19.;
/// `--lh`: the page's line.
pub(crate) const LH: f32 = 20.;
pub(crate) const LH_21: f32 = 21.;
pub(crate) const LH_26: f32 = 26.;
/// Under Home's figures: the head's title (`FIGURE`), a tile's number (`STAT`), the first run's promise (`HERO`).
pub(crate) const LH_24: f32 = 24.;
pub(crate) const LH_30: f32 = 30.;
pub(crate) const LH_34: f32 = 34.;
pub(crate) const LH_40: f32 = 40.;
/// A keycap is its glyph's size and this tall (11 px glyphs in 20 px caps), and at least as wide.
pub(crate) const KEYCAP_UP: f32 = 9.;
/// In a keycap, ⌘ ⌥ ⌃ (from the system's face) and ⇧ are set this much over the letters, so they look as big as a
/// letter beside them (keycap.rs `optical`).
pub(crate) const KEYCAP_MOD_UP: f32 = 1.;
/// And ↵ ⌫, which the faces draw small, this much.
pub(crate) const KEYCAP_SYM_UP: f32 = 2.;
/// A one-line label set solid but for this (the minimap's names).
pub(crate) const TIGHT_LEAD: f32 = 2.;
/// A state mark's glyph (✗, ⊘, ✓, ▸) is set this much over the mark's size, so it reads as big as the discs beside it.
pub(crate) const MARK_GLYPH_UP: f32 = 4.;
/// And on a line this much over the mark's size.
pub(crate) const MARK_GLYPH_LEAD: f32 = 2.;
/// A key's ↵ ⌫ ⇧ ⌘ are set this much over the mono letters beside them (widgets.rs `key_runs`).
pub(crate) const KEY_GLYPH_UP: f32 = 3.;

// ── weights ── each one is a face of its own: assets/fonts cuts Geist at 400, 500, 600, 650, 700 and 750 and Geist
// Mono at 400 to 700 from the variable fonts, so Go's 650 and 750 draw exactly.

/// Body, values, captions: Go's 400.
pub(crate) const REGULAR: FontWeight = FontWeight(400.);
/// Buttons, segments, kbd in a button, column heads: Go's 500.
pub(crate) const MEDIUM: FontWeight = FontWeight(500.);
/// Names in rows, state words, `b`, key chips, small uppercase headings: Go's 600.
pub(crate) const SEMIBOLD: FontWeight = FontWeight(600.);
/// Page, card, dialog and tile headings: Go's 650.
pub(crate) const HEADING: FontWeight = FontWeight(650.);
/// Group captions (`.gl`, `.qh`), tags, badges: Go's 700.
pub(crate) const BOLD: FontWeight = FontWeight(700.);

/// `font-variant-numeric: tabular-nums` (the strip, memory, tables): figures one width, so a number that changes
/// does not shift what follows it.
pub(crate) fn tabular() -> gpui::FontFeatures {
    gpui::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
}

#[cfg(test)]
mod tests;
