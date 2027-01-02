//! What a system has none of here: the Dock and AppKit's window calls off macOS, and a tray on Windows, for now.

#[cfg(not(target_os = "linux"))]
use super::{Icons, MenuEntry, OnPick, OnTray, TrayIcon};
#[cfg(not(target_os = "linux"))]
use std::io;

#[cfg(not(target_os = "linux"))]
pub(super) struct Tray;

#[cfg(not(target_os = "linux"))]
impl Tray {
    pub(super) fn install(_: Icons, _: &str, _: &[MenuEntry], _: OnPick) -> io::Result<Tray> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no menu-bar item on this system yet",
        ))
    }

    pub(super) fn listen(&self, _: OnTray) {}

    pub(super) fn is_shown(&self) -> bool {
        false
    }

    pub(super) fn set_menu(&self, _: &[MenuEntry]) {}

    pub(super) fn set_icon(&self, _: TrayIcon) {}

    pub(super) fn set_tooltip(&self, _: &str) {}

    pub(super) fn icon_frame(&self) -> Option<[f64; 4]> {
        None
    }

    pub(super) fn open_menu(&self) {}

    pub(super) fn close_menu(&self) {}

    pub(super) fn menu_text(&self) -> String {
        String::new()
    }

    pub(super) fn choose(&self, _: &[&str]) -> Result<String, String> {
        Err("no menu-bar item on this system yet".to_owned())
    }

    pub(super) fn shown_icon(&self) -> Option<(TrayIcon, [f64; 2])> {
        None
    }
}

pub(super) fn dock_badge(_: Option<&str>) {}

pub(super) fn dock_badge_now() -> Option<String> {
    None
}

pub(super) fn ask_notifications() {}

pub(super) fn hands_off() -> usize {
    0
}

pub(super) fn give_back_memory() -> usize {
    0
}

pub(super) fn float_over() -> usize {
    0
}

pub(super) fn bring_back() -> usize {
    0
}

pub(super) fn holds_input() -> (bool, usize) {
    (false, 0)
}

pub(super) fn display_asleep() -> bool {
    false
}
