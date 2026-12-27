//! Whether the item shows, from what the desktop has said. The desktop's tray is two parts: a watcher, which owns
//! a name on the bus and keeps the list of items, and a host, which draws them. The item shows once a watcher has accepted it and
//! says a host is there: a watcher alone (KDE runs one with no tray in any panel) draws nothing.

use std::num::NonZeroU32;

/// What to do about something the bus said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ask {
    Nothing,
    /// Ask the watcher to take the item.
    Register,
    /// Ask the watcher whether a host draws its items.
    Host,
}

/// The conversation with the watcher. A question is remembered by its message's serial, so an answer from a watcher that has
/// since left is nobody's.
#[derive(Debug, Default)]
pub(super) struct Watch {
    registering: Option<NonZeroU32>,
    asking: Option<NonZeroU32>,
    accepted: bool,
    host: bool,
}

impl Watch {
    pub(super) fn shows(&self) -> bool {
        self.accepted && self.host
    }

    /// Whether a watcher has the item, or has been asked to take it: it may have read the item already.
    pub(super) fn heeds(&self) -> bool {
        self.accepted || self.registering.is_some()
    }

    /// The watcher's name has another owner: a watcher that came (or took over), or none.
    pub(super) fn owner(&mut self, there: bool) -> Ask {
        *self = Watch::default();
        if there { Ask::Register } else { Ask::Nothing }
    }

    /// The watcher said a host came or went.
    pub(super) fn hosts_changed(&self) -> Ask {
        if self.accepted {
            Ask::Host
        } else {
            Ask::Nothing
        }
    }

    /// `ask` went out as the message `serial`.
    pub(super) fn asked(&mut self, ask: Ask, serial: NonZeroU32) {
        match ask {
            Ask::Register => self.registering = Some(serial),
            Ask::Host => self.asking = Some(serial),
            Ask::Nothing => {}
        }
    }

    /// An answer to the message `serial`: `Ok` with the value it carried, if it is one of ours; `Err` for a refusal.
    pub(super) fn answered(&mut self, serial: NonZeroU32, said: Result<Option<bool>, ()>) -> Ask {
        if self.registering == Some(serial) {
            self.registering = None;
            self.accepted = said.is_ok();
            return if self.accepted {
                Ask::Host
            } else {
                Ask::Nothing
            };
        }
        if self.asking == Some(serial) {
            self.asking = None;
            // A watcher that does not know the question draws its own items.
            self.host = said.ok().flatten().unwrap_or(true);
        }
        Ask::Nothing
    }
}
