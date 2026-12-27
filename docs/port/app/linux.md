# The desktop app on Linux

What the app does differently on Linux, why, and what is left before it can be released there. The release gate
(`docs/port/core/RELEASE.md`, "The Linux app gate") stays off until the list at the end is done.

## The tray

Code: `crates/doze-os/src/ui/linux/`. The app hands it the same `MenuEntry` lines, icons and hover text as on a Mac.

A Linux tray is not part of the system. It is a program (a panel, or a GNOME extension) that owns the bus name
`org.kde.StatusNotifierWatcher`; an app puts a StatusNotifierItem on the session bus and asks the watcher to take it, and
the panel reads the menu over `com.canonical.dbusmenu`. So the app cannot assume that its item shows:

- `Tray::is_shown` is true only when the watcher has accepted the item **and** says that a panel draws its items
  (`IsStatusNotifierHostRegistered`).
- With no watcher, or one that refuses, the item waits. It asks again when a watcher takes the name, and only then:
  nothing is polled.
- A missing tray is told to the app after ten seconds, once. Panels restart, and at login they may come after the app.
- GNOME turns its extensions off behind the lock screen, the tray with them. So before telling, the item asks
  `org.gnome.ScreenSaver` whether the screen is locked, and if it is, starts the ten seconds again at the unlock.

It speaks zbus itself rather than through `ksni`, the crate made for this. Measured on arm64 (2026-12-26) in a small
program that links the D-Bus code GPUI links, with the item in an Xfce panel for a minute:

| | zbus directly | `ksni` 0.3.9 |
|---|---|---|
| Packages added to the app | 0 | 4 |
| Release size over the same program with no tray | 106 kB | 299 kB |
| Idle wakes in 60 s | 0 | 120 |

The wakes are the `blocking` crate's pool, on which zbus connects its socket: from 1.7 its idle threads never end, and wake
twice a second. The item connects its own socket, so it never starts the pool; and the app, whose GPUI does, holds the crate
under 1.7 (`apps/doze-app/Cargo.toml`). The size was measured just before that change.

An open menu is left as it is: what changed meanwhile is told when it closes. Xfce never says that a menu closed, only that
one is about to show, so there a line chosen or a minute with no sign of it counts as closed.

What the menu does not carry: key equivalents (`MenuEntry`'s ⌘ keys do not work from a tray menu on Linux). The icon is
painted in doze's amber, because a Linux tray does not tint a template image and may be dark or light.

### Closing the window

The app is never running with neither a window nor an item in a tray (`apps/doze-app/src/around/presence.rs`):

| When | A tray shows the item | No tray |
|---|---|---|
| The window is closed | the app stays in the tray | the app quits, as Quit does; the stacks keep running in their daemons |
| The tray goes while the window is closed | – | the window comes back after the ten seconds |
| A start with no window (`--menu-bar`, at login) | nothing opens | the window opens after the ten seconds |
| A tray comes later | the item is put there | |

A click on the item opens the window. A second launch hands over to the first and opens its window, tray or not.

### Which desktops have one

Seen: Xfce (`xfce4-panel` 4.18). From the desktops' own documentation, not tried here:

| Desktop | Tray |
|---|---|
| KDE Plasma, Cinnamon, MATE, Budgie, LXQt | built in |
| Ubuntu's GNOME | the AppIndicator extension, installed and on by default |
| GNOME elsewhere (Fedora, Debian, Arch) | none; the "AppIndicator and KStatusNotifierItem Support" extension adds it |
| Sway, Hyprland and the like | the bar's tray, where the bar has one (waybar does) |

## The window

- GPUI needs its `wayland` and `x11` features, or its Linux platform is the headless one and no window is ever shown
  (`apps/doze-app/Cargo.toml`).
- Most desktops draw a title bar. GNOME on Wayland does not: there the app draws minimise, maximise and close, and
  resizes from its edges (`apps/doze-app/src/shell/frame.rs`).
- With neither `WAYLAND_DISPLAY` nor `DISPLAY` set the app says so and exits 1.
- The window's app id is `doze`, the `StartupWMClass` of `packaging/linux/doze.desktop`.

## What is left before a release

Sizes are working days for one builder, and guesses.

| What | Size |
|---|---|
| Keyboard shortcuts: they are `cmd-`, which GPUI reads as the Super key, and most desktops keep Super for themselves. They need Ctrl (or Ctrl+Shift where the Shell terminal wants Ctrl), chosen per action, and hints that say so; the hints now read "Win+K" and "UpDown" | 2, after a decision on the keys |
| Notifications: off, because the app only asks for them from inside a `.app` (`around::bundled`). GPUI can send them on Linux | 1 |
| The containers engine: the app sets it up at its start on macOS only (`own::install_engine`); on Linux a person runs `doze containers install` | 1–2 |
| "Open a terminal here" runs `x-terminal-emulator`, which only Debian and its relatives have | 0.5 |
| Bringing the window forward: a second launch or a tray click opens a closed window, but on Wayland an open one behind others needs an activation token to come forward | 1 |
| Memory: `give_back_memory` does nothing on Linux when the window closes | 0.5 |
| Packages: check `depends` against `ldd` and what is opened at run time (Vulkan, Wayland, EGL), install the deb and the rpm on clean machines, open at login, `doze://` links | 1–2 |
| x86_64: only arm64 has been built and run | 0.5 |
| CI: a job that builds the app on Linux and opens it on a virtual display, so it does not break unseen | 1 |
| By eye on real desktops: GNOME (Ubuntu, Fedora) and KDE, Wayland and X11, dark and light panels, fractional scaling | 2 |
