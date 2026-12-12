//! A terminal's screen, with no UI: what a shell wrote, kept as a grid with its scrollback; what is drawn of it now
//! ([`Frame`]); the bytes a key, a paste or the wheel sends ([`keys`]); and the text a person selects and copies.
//!
//! The grid and the escape sequences are Alacritty's (`alacritty_terminal`); its pty and event loop are not used:
//! the bytes come from wherever the caller reads them (the app: a container's shell over the engine's stream), and
//! what the terminal answers (a cursor report, a size) is handed back from [`Screen::feed`] to be sent the same way.
//! Nothing here waits, spawns or keeps time.

mod colour;
mod frame;
pub mod keys;
mod screen;

pub use colour::{Colour, Palette};
pub use frame::{Cursor, Frame, Run, Shape};
pub use screen::{Pick, Screen, Size};

/// How many lines of scrollback a screen keeps above what shows.
pub const SCROLLBACK: usize = 5_000;
