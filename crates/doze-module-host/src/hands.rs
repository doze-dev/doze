//! The connections each hand-off (`wire.accept`) in flight has counted against its instance. A module counts a spliced
//! connection with `wire.acquire` and gives it back with `wire.release`; the host owns the count, so whatever the
//! module does, a hand-off's counts end with it: given back by the module, or else when the call ends (answered,
//! failed, dropped, or the module gone without a word). Before, the count was the module's to give back: a module
//! stopped mid-splice (the pool's idle reap) left its connections counted for ever and the instance never slept.

use crate::services::{Backends, Held};
use doze_module_proto::msg::error::{Error, ErrorKind};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// One hand-off's instance and the connections it holds. A connection the host did not count (its instance no longer
/// declared, or no engine yet) is held as `None`, so the module's release of it still pairs with its acquire.
struct Hand {
    instance: String,
    held: Vec<Option<Held>>,
}

/// Every hand-off of one module process in flight, by call id.
#[derive(Default)]
pub(crate) struct Hands(Mutex<HashMap<u32, Hand>>);

impl std::fmt::Debug for Hands {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hands")
            .field("open", &self.lock().len())
            .finish()
    }
}

fn refused(message: &str) -> Error {
    Error::new(ErrorKind::Invalid, message)
}

impl Hands {
    fn lock(&self) -> MutexGuard<'_, HashMap<u32, Hand>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hand-off `id` of a connection to `instance` starts (before its call is sent).
    pub(crate) fn open(&self, id: u32, instance: &str) {
        let before = self.lock().insert(
            id,
            Hand {
                instance: instance.to_string(),
                held: Vec::new(),
            },
        );
        // Call ids are not reused on one channel.
        debug_assert!(before.is_none(), "hand-off {id} opened twice");
    }

    /// One more connection counted for hand-off `id`, through `backends`. Refused (nothing counted) for a hand-off
    /// that is not open or of another instance.
    pub(crate) fn acquire(
        &self,
        id: Option<u32>,
        instance: &str,
        backends: &dyn Backends,
    ) -> Result<(), Error> {
        let mut hands = self.lock();
        let hand = id
            .and_then(|id| hands.get_mut(&id))
            .ok_or_else(|| refused("no hand-off of a connection is in flight for this call"))?;
        if hand.instance != instance {
            return Err(refused("the hand-off is of another instance"));
        }
        // Counted under the lock, so a hand-off that ends now cannot miss it.
        hand.held.push(backends.acquire(instance));
        Ok(())
    }

    /// One connection of hand-off `id` given back. Refused when it holds none (a second release): a count never goes
    /// below what was acquired.
    pub(crate) fn release(&self, id: Option<u32>, instance: &str) -> Result<(), Error> {
        let given = {
            let mut hands = self.lock();
            let hand = id
                .and_then(|id| hands.get_mut(&id))
                .ok_or_else(|| refused("no hand-off of a connection is in flight for this call"))?;
            if hand.instance != instance {
                return Err(refused("the hand-off is of another instance"));
            }
            hand.held
                .pop()
                .ok_or_else(|| refused("the hand-off holds no connection to release"))?
        };
        // Given back outside the lock (the engine takes its own).
        drop(given);
        Ok(())
    }

    /// Hand-off `id` ended: what it still held is given back; how many that was.
    pub(crate) fn close(&self, id: u32) -> usize {
        let hand = self.lock().remove(&id);
        hand.map_or(0, |h| h.held.iter().flatten().count())
    }

    /// Hand-offs in flight.
    #[cfg(test)]
    pub(crate) fn open_count(&self) -> usize {
        self.lock().len()
    }
}

/// Closes a hand-off when dropped: when its call ends, however it ends.
pub(crate) struct Closing<'a> {
    pub(crate) hands: &'a Hands,
    pub(crate) id: std::sync::OnceLock<u32>,
}

impl Drop for Closing<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id.get() {
            self.hands.close(*id);
        }
    }
}

#[cfg(test)]
#[path = "hands_tests.rs"]
mod tests;
