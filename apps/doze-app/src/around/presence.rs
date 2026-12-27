//! The app is always somewhere a person can find it: its window, or its item in a tray that shows it.
//!
//! On a Mac the menu bar is always there, so closing the window leaves the item. A Linux desktop may have no tray (GNOME
//! as it ships has none), may lose it (a panel restarted, an extension turned off) or may start it after the app. So
//! there, and on any system whose tray doze does not fill yet:
//!
//! - closing the window with no tray quits the app. Nothing is lost that Quit would keep: the stacks run in daemons of
//!   their own, and the window opens as it was;
//! - a tray that goes while the window is closed brings the window back, once it is gone for good
//!   (`TrayEvent::Gone`: not for a panel that restarts, nor behind a locked screen);
//! - the same for a start with no window (`--menu-bar`, at login) that finds no tray.
//!
//! A click on the item opens the window. A second launch does too, whatever the tray (`crate::single`).

use doze_os::ui::TrayEvent;
use gpui::{App, AsyncApp};

use super::{around, window_open};

/// What the app does so that it can be found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keep {
    /// It can be found as it is.
    AsIs,
    Quit,
    OpenWindow,
}

/// When it is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum When {
    /// The person closed the window.
    Closed,
    /// There is no tray, and none is about to come.
    NoTray,
}

fn keep(when: When, window: bool, tray: bool) -> Keep {
    match (when, window || tray) {
        (_, true) => Keep::AsIs,
        (When::Closed, false) => Keep::Quit,
        (When::NoTray, false) => Keep::OpenWindow,
    }
}

/// Whether a person can see the item now.
fn tray_shows(cx: &mut App) -> bool {
    around(cx)
        .and_then(|a| a.menu.as_ref())
        .is_some_and(|m| m.tray().is_shown())
}

fn act(cx: &mut App, when: When) {
    // A Mac's menu bar is always there, and a scripted run closes its windows on purpose.
    if cfg!(target_os = "macos") || crate::handsoff::on() {
        return;
    }
    match keep(when, window_open(cx), tray_shows(cx)) {
        Keep::AsIs => {}
        Keep::Quit => cx.quit(),
        Keep::OpenWindow => crate::app::open(cx),
    }
}

/// Listens to the tray.
pub(super) fn start(cx: &mut App) {
    if cfg!(target_os = "macos") {
        return;
    }
    let (tx, events) = async_channel::unbounded();
    let Some(m) = around(cx).and_then(|a| a.menu.as_ref()) else {
        // No tray doze can fill: a start with no window opens one (on the loop's next turn, once the app is up).
        cx.spawn(async move |cx: &mut AsyncApp| cx.update(|cx| act(cx, When::NoTray)))
            .detach();
        return;
    };
    m.tray().listen(Box::new(move |e| {
        let _ = tx.try_send(e);
    }));
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Ok(e) = events.recv().await {
            cx.update(|cx| match e {
                TrayEvent::Clicked => crate::app::open(cx),
                TrayEvent::Gone => act(cx, When::NoTray),
                TrayEvent::Shown => {}
            });
        }
    })
    .detach();
}

/// The last window closed.
pub(crate) fn window_closed(cx: &mut App) {
    act(cx, When::Closed);
}

#[cfg(test)]
mod tests {
    use super::{Keep, When, keep};

    #[test]
    fn the_app_is_never_left_with_neither_a_window_nor_a_tray() {
        for when in [When::Closed, When::NoTray] {
            for (window, tray) in [(true, true), (true, false), (false, true)] {
                assert_eq!(
                    keep(when, window, tray),
                    Keep::AsIs,
                    "{when:?} {window} {tray}"
                );
            }
        }
        assert_eq!(keep(When::Closed, false, false), Keep::Quit);
        assert_eq!(keep(When::NoTray, false, false), Keep::OpenWindow);
    }
}
