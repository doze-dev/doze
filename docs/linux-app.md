# The desktop app on Linux

The app builds and opens on Linux. It is not released there: the release builds it only when asked
([releasing.md](releasing.md#the-app-for-linux)). This page says what is different and what is missing.

## The tray

On Linux a tray is a program of the desktop, and some desktops have none. The app puts its item on the session bus and
asks the tray to show it.

| The desktop | Tray |
|---|---|
| Xfce (tried), KDE, Cinnamon, MATE, Budgie, LXQt | built in |
| GNOME on Ubuntu | an extension that is installed and on |
| GNOME elsewhere | none, until the person installs the AppIndicator extension |
| Sway, Hyprland | the bar's, if it has one |

The app is never running with neither a window nor a tray item. With a tray, closing the window leaves the app in it.
Without one, closing the window quits, and the projects go on. If the tray goes away while the window is closed, the
window comes back after ten seconds. Those ten seconds are there because panels restart. Behind a locked screen GNOME
has no tray either, so there the count starts at the unlock.

The code is `crates/doze-os/src/ui/linux` and speaks D-Bus itself. The usual crate for this, `ksni`, woke the
processor 120 times a minute while nothing happened. For the same reason `apps/doze-app/Cargo.toml` keeps the crate
`blocking` under 1.7.

## The window

GPUI needs its `wayland` and `x11` features; without them it runs with no window at all. GNOME on Wayland draws no
title bar, so the app draws the buttons and the edges there (`apps/doze-app/src/shell/frame.rs`). Without
`WAYLAND_DISPLAY` and `DISPLAY` it says so and ends.

## What is missing

- Keyboard shortcuts use the Super key, which most desktops keep for themselves. They need Ctrl, and hints that say
  so.
- Notifications are off.
- The app does not set up the container engine; a person runs `doze containers install`.
- "Open a terminal here" works on Debian and its relatives only.
- On Wayland a window behind others does not come forward.
- Memory is not given back when the window closes.
- The packages were never installed on a clean machine, and only arm64 was tried.
- No CI job builds the app on Linux.
