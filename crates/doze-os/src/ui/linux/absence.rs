//! When a missing tray is news. A desktop's tray goes for a second or two while its panel restarts, and at login it may
//! come after the app: so an absence is told once it has lasted a grace. And GNOME turns its extensions off while the screen is
//! locked, the tray among them: an absence is not told then, and the grace starts again when the screen is unlocked.

use std::num::NonZeroU32;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    /// The item shows, or the app has been told that it does not.
    Rest,
    /// Missing, until then unsaid.
    Until(Instant),
    /// The grace has passed; the desktop has been asked, in the message with this serial, whether the screen is locked.
    Asking(Option<NonZeroU32>),
    /// Missing behind a locked screen.
    Locked,
}

#[derive(Debug)]
pub(super) struct Absence {
    grace: Duration,
    at: At,
}

impl Absence {
    /// Before the first tray: missing from now.
    pub(super) fn new(grace: Duration, now: Instant) -> Absence {
        Absence {
            grace,
            at: At::Until(now + grace),
        }
    }

    /// When to [`Absence::due`], if anything waits for a time.
    pub(super) fn deadline(&self) -> Option<Instant> {
        match self.at {
            At::Until(t) => Some(t),
            _ => None,
        }
    }

    /// The item came or went.
    pub(super) fn shows(&mut self, shows: bool, now: Instant) {
        self.at = if shows {
            At::Rest
        } else {
            At::Until(now + self.grace)
        };
    }

    /// The deadline has passed: the lock is to be asked about.
    pub(super) fn due(&mut self) {
        self.at = At::Asking(None);
    }

    /// The question about the lock went out as the message `serial`.
    pub(super) fn asked(&mut self, serial: NonZeroU32) {
        self.at = At::Asking(Some(serial));
    }

    /// An answer to the message `serial`; whether the absence is to be told now. A desktop that knows of no lock has
    /// none.
    pub(super) fn answered(&mut self, serial: NonZeroU32, locked: bool) -> bool {
        if self.at != At::Asking(Some(serial)) {
            return false;
        }
        self.at = if locked { At::Locked } else { At::Rest };
        !locked
    }

    /// The desktop said the screen was locked or unlocked.
    pub(super) fn lock(&mut self, locked: bool, now: Instant) {
        if self.at == At::Locked && !locked {
            self.at = At::Until(now + self.grace);
        }
    }
}
