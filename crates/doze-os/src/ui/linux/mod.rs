//! The tray on Linux: a StatusNotifierItem and its menu (`com.canonical.dbusmenu`) on the session bus, by zbus.
//!
//! - `bus` is the item's one thread: it answers the desktop, says what changed, and knows whether the item shows;
//! - `absence` is when a missing tray is news;
//! - `watch` is what the desktop's tray (its StatusNotifierWatcher) has said, and so whether the item shows;
//! - `item` is the item's properties, `menu` the menu as the protocol tells it, `picture` the icons as pixels.
//!
//! The thread sleeps in the kernel until the desktop asks something or the app changed something: nothing is polled. zbus's
//! own executor runs on it too, so zbus starts no thread; async-io's one reactor thread is the process's, shared with
//! GPUI's portal code.

mod absence;
mod bus;
mod item;
mod menu;
mod picture;
#[cfg(test)]
mod tests;
mod watch;

pub(super) use super::unsupported::{
    ask_notifications, bring_back, dock_badge, dock_badge_now, float_over, give_back_memory,
    hands_off, holds_input,
};

use super::{Icons, MenuEntry, OnPick, OnTray, TrayEvent, TrayIcon};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use async_channel::Sender;

/// How long a tray may be missing before the app is told.
const GRACE: Duration = Duration::from_secs(10);

/// Where the item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// In a tray, on screen.
    Shown,
    /// Nowhere, for now.
    Between,
    /// Nowhere, and the app has been told.
    Nowhere,
}

/// What the item says and what is known of it: the app's thread writes it, the bus thread reads it out to the desktop.
struct Face {
    icon: TrayIcon,
    tooltip: String,
    menu: menu::Menu,
    place: Place,
}

/// The face and who hears of it, shared by the two threads. The lock is never held while either waits.
struct Shared {
    face: Mutex<Face>,
    pictures: picture::Pictures,
    on_pick: Mutex<OnPick>,
    listener: Mutex<Option<OnTray>>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn face(&self) -> MutexGuard<'_, Face> {
        held(&self.face)
    }

    fn picked(&self, id: u32) {
        held(&self.on_pick)(id);
    }

    fn tell(&self, event: TrayEvent) {
        if let Some(f) = held(&self.listener).as_ref() {
            f(event);
        }
    }

    /// Notes where the item is, and tells the app what it is to hear of. Whether it moved.
    fn moved(&self, to: Place) -> bool {
        if std::mem::replace(&mut self.face().place, to) == to {
            return false;
        }
        match to {
            Place::Shown => self.tell(TrayEvent::Shown),
            Place::Nowhere => self.tell(TrayEvent::Gone),
            Place::Between => {}
        }
        true
    }
}

/// The item. Dropping it closes `changed`, which ends its thread and its connection: the desktop takes the item away.
pub(super) struct Tray {
    shared: Arc<Shared>,
    /// Pokes the bus thread: the face changed. One poke waits at most; the thread reads the newest face.
    changed: Sender<()>,
}

impl Tray {
    pub(super) fn install(
        icons: Icons,
        tooltip: &str,
        menu: &[MenuEntry],
        on_pick: OnPick,
    ) -> io::Result<Tray> {
        Self::on(None, GRACE, icons, tooltip, menu, on_pick)
    }

    /// On the bus at `address`, or the session's (`None`); a tray missing for `grace` is told.
    fn on(
        address: Option<String>,
        grace: Duration,
        icons: Icons,
        tooltip: &str,
        menu: &[MenuEntry],
        on_pick: OnPick,
    ) -> io::Result<Tray> {
        let shared = Arc::new(Shared {
            face: Mutex::new(Face {
                icon: TrayIcon::Calm,
                tooltip: tooltip.to_owned(),
                menu: menu::Menu::new(menu),
                place: Place::Between,
            }),
            pictures: picture::Pictures::load(&icons)?,
            on_pick: Mutex::new(on_pick),
            listener: Mutex::new(None),
        });
        let (changed, changes) = async_channel::bounded(1);
        let theirs = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("doze-tray".into())
            .spawn(move || {
                // No bus, or the bus went: there is no tray, and nothing to try again (a session's bus lives as long
                // as the session).
                if let Err(e) = zbus::block_on(bus::run(address, grace, &theirs, &changes)) {
                    eprintln!("doze: no tray: {e}");
                }
                theirs.moved(Place::Nowhere);
            })?;
        Ok(Tray { shared, changed })
    }

    fn change(&self, f: impl FnOnce(&mut Face)) {
        f(&mut self.shared.face());
        let _ = self.changed.try_send(());
    }

    pub(super) fn listen(&self, f: OnTray) {
        *held(&self.shared.listener) = Some(f);
        // What happened before anyone listened.
        let place = self.shared.face().place;
        match place {
            Place::Shown => self.shared.tell(TrayEvent::Shown),
            Place::Nowhere => self.shared.tell(TrayEvent::Gone),
            Place::Between => {}
        }
    }

    pub(super) fn is_shown(&self) -> bool {
        self.shared.face().place == Place::Shown
    }

    pub(super) fn set_menu(&self, menu: &[MenuEntry]) {
        self.change(|f| f.menu.set(menu, Instant::now()));
    }

    pub(super) fn set_icon(&self, icon: TrayIcon) {
        self.change(|f| f.icon = icon);
    }

    pub(super) fn set_tooltip(&self, tooltip: &str) {
        self.change(|f| tooltip.clone_into(&mut f.tooltip));
    }

    /// The desktop draws the item and tells nobody where.
    pub(super) fn icon_frame(&self) -> Option<[f64; 4]> {
        None
    }

    /// The desktop opens the menu; an item cannot.
    pub(super) fn open_menu(&self) {}

    pub(super) fn close_menu(&self) {}

    pub(super) fn menu_text(&self) -> String {
        self.shared.face().menu.text()
    }

    pub(super) fn choose(&self, path: &[&str]) -> Result<String, String> {
        let (id, title) = self.shared.face().menu.find(path)?;
        self.shared.picked(id);
        Ok(title)
    }

    pub(super) fn shown_icon(&self) -> Option<(TrayIcon, [f64; 2])> {
        let side = f64::from(self.shared.pictures.side()?);
        Some((self.shared.face().icon, [side, side]))
    }
}
