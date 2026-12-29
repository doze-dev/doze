//! Who is inside the daemon: every connection its front lets in, and every job that changes something for a project.
//! One lock counts them in and shuts the door, so a daemon that ends because nobody uses it cuts nobody off: a
//! connection is counted before anything is done for it, or finds the door shut and is never served.
//!
//! The daemon of the containers projects share is shut this way: a newer doze takes its place (`share.stop`), nobody used
//! them for a while, or it is told to stop, whoever is inside. What is asked of it later did nothing, and is asked of the
//! next daemon. A project's own is shut in one case, before anything of it woke (`give_way`, `crate::came_back`).

use std::sync::{Arc, Mutex};
use tokio::sync::watch;

#[derive(Debug, Default)]
struct Room {
    inside: usize,
    shut: bool,
}

/// The one door of a daemon. Copies are the same one.
#[derive(Debug, Clone)]
pub struct Door {
    room: Arc<Mutex<Room>>,
    shut: Arc<watch::Sender<bool>>,
}

impl Default for Door {
    fn default() -> Door {
        Door {
            room: Arc::default(),
            shut: Arc::new(watch::Sender::new(false)),
        }
    }
}

/// One that is inside, until it is dropped.
#[derive(Debug)]
pub struct Entered {
    room: Arc<Mutex<Room>>,
}

impl Drop for Entered {
    fn drop(&mut self) {
        let mut room = crate::lock(&self.room);
        room.inside = room.inside.saturating_sub(1);
    }
}

impl Door {
    /// In, and counted; `None` once the door is shut.
    #[must_use]
    pub fn enter(&self) -> Option<Entered> {
        let mut room = crate::lock(&self.room);
        if room.shut {
            return None;
        }
        room.inside += 1;
        Some(Entered {
            room: self.room.clone(),
        })
    }

    /// Shuts it for good, whoever is inside.
    pub fn close(&self) {
        crate::lock(&self.room).shut = true;
        self.shut.send_replace(true);
    }

    #[must_use]
    pub fn is_shut(&self) -> bool {
        crate::lock(&self.room).shut
    }

    /// Shuts it for good if nobody is inside and `idle`, asked under the same lock, says so too. Whether it is shut now.
    pub fn shut_if_empty(&self, idle: impl FnOnce() -> bool) -> bool {
        let mut room = crate::lock(&self.room);
        if !room.shut {
            if room.inside > 0 || !idle() {
                return false;
            }
            room.shut = true;
            self.shut.send_replace(true);
        }
        true
    }

    /// Comes back once it is shut.
    pub async fn shut(&self) {
        let mut shut = self.shut.subscribe();
        if shut.wait_for(|s| *s).await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn it_shuts_only_on_an_empty_room_and_for_good() {
        let door = Door::default();
        let one = door.enter().unwrap();
        assert!(!door.shut_if_empty(|| true));
        let two = door.enter().unwrap();
        drop(one);
        assert!(!door.shut_if_empty(|| true));
        drop(two);
        assert!(!door.shut_if_empty(|| false), "somebody says it is in use");
        assert!(door.shut_if_empty(|| true));
        assert!(door.enter().is_none());
        assert!(door.shut_if_empty(|| false), "asked again, it is shut");
    }

    #[test]
    fn closed_it_lets_nobody_in_whoever_is_inside() {
        let door = Door::default();
        let _inside = door.enter().unwrap();
        door.close();
        assert!(door.is_shut() && door.enter().is_none());
    }

    /// Whoever got in was inside when the door was tried: it was never shut on one.
    #[test]
    fn nobody_is_shut_in() {
        for _ in 0..200 {
            let door = Door::default();
            let shut = AtomicBool::new(false);
            std::thread::scope(|s| {
                for _ in 0..4 {
                    s.spawn(|| {
                        while let Some(_inside) = door.enter() {
                            assert!(!shut.load(Ordering::SeqCst), "served after it was shut");
                            std::hint::spin_loop();
                        }
                    });
                }
                s.spawn(|| {
                    while !door.shut_if_empty(|| {
                        shut.store(true, Ordering::SeqCst);
                        true
                    }) {}
                });
            });
        }
    }
}
