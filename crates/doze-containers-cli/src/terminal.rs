//! The terminal handed to a container (`run -it`, `exec -it`): raw mode for as long as the session lasts. Through crossterm,
//! which the live view already brings, so it adds nothing. Its size is `doze_os::terminal`'s to say.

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
