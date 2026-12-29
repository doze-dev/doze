//! The terminal handed to a container (`run -it`, `exec -it`): raw mode for as long as the session lasts, and its
//! size. Through crossterm, which the live view already brings, so it adds nothing.

use ratatui_crossterm::crossterm::terminal;

/// Raw mode, until dropped.
#[derive(Debug)]
pub struct Raw(());

impl Drop for Raw {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

/// Puts this process's terminal in raw mode; `None` when it cannot be.
#[must_use]
pub fn raw() -> Option<Raw> {
    terminal::enable_raw_mode().ok().map(|()| Raw(()))
}

/// This process's terminal's size: columns, then rows. `None` when it has none, or has gone: crossterm's own `size` then
/// starts `tput` twice, each time it is asked, and takes what that makes up.
#[must_use]
pub fn size() -> Option<(u16, u16)> {
    terminal::window_size().ok().map(|w| (w.columns, w.rows))
}
