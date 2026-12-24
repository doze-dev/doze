//! Which containers are shared, on the record: one goes on with the first project that asks for its image, and off with
//! the last one that lets its part go.

use super::ask::{Asker, Room, join};
use super::parts::Parts;
use super::{key, words};
use crate::random::hex as random;
use doze_config::shared_image::SharedImage;
use doze_fs::fs::Fs;

/// What an ask put on the record, so that it can be taken back.
#[derive(Debug, Clone)]
pub(crate) struct Entered {
    pub key: String,
    /// The part was not there before.
    new: bool,
}

/// What the record says of one container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub image: String,
    /// The port on 127.0.0.1 that its projects were told: it is that one for as long as there is one.
    pub told: Option<u16>,
    pub off: bool,
    /// Nobody has a part of it: it was on its way out when the daemon stopped.
    pub empty: bool,
}

impl<F: Fs> Parts<F> {
    /// `who`'s part of the container of `image`, on the record from now on, and the container with it when nobody had one;
    /// `numbers` is how many parts it has room for.
    ///
    /// # Errors
    /// The join table's (`ask.rs`), or the record's.
    pub(crate) async fn enter(
        &self,
        image: &SharedImage,
        numbers: Option<u32>,
        (stack, dir): (String, String),
    ) -> Result<Entered, String> {
        let image = image.clone();
        self.blocking(move |me| {
            let entered = me.0.store.change(|users| {
                let key = key::enter(users, &image);
                let had = |s: &super::store::Shared| s.parts.iter().any(|r| r.stack == stack);
                let new = !users.get(&key).is_some_and(had);
                let room = Room {
                    container: &key,
                    numbers,
                };
                let who = Asker {
                    stack: &stack,
                    dir: &dir,
                };
                join(users, room, who, || random(16))?;
                Ok(Entered { key, new })
            })?;
            me.nudge();
            Ok(entered)
        })
        .await
    }

    /// Takes back what [`Parts::enter`] put there for `stack`, and nothing that was there before.
    ///
    /// # Errors
    /// The record's.
    pub(crate) async fn take_back(&self, entered: &Entered, stack: &str) -> Result<(), String> {
        if !entered.new {
            return Ok(());
        }
        let (key, stack) = (entered.key.clone(), stack.to_owned());
        self.blocking(move |me| {
            me.0.store.change(|users| {
                if let Some(s) = users.get_mut(&key) {
                    s.parts.retain(|r| r.stack != stack);
                    if s.parts.is_empty() {
                        users.remove(&key);
                    }
                }
                Ok(())
            })
        })
        .await
    }

    /// The key of `image`'s container; an error in words when nobody has a part of one, or the record cannot be read.
    pub(crate) async fn key_of(&self, image: &SharedImage) -> Result<String, String> {
        let image = image.clone();
        self.blocking(move |me| {
            let users = me.0.store.users()?;
            key::find(&users, &image).ok_or_else(|| words::unused(&image.to_string()))
        })
        .await
    }

    /// Every container's key.
    ///
    /// # Errors
    /// The record cannot be read.
    pub(crate) async fn keys(&self) -> Result<Vec<String>, String> {
        self.blocking(|me| Ok(me.0.store.users()?.keys().cloned().collect()))
            .await
    }

    /// What the record says of `key`.
    ///
    /// # Errors
    /// It is not there, or the record cannot be read.
    pub(crate) async fn listed(&self, key: &str) -> Result<Listed, String> {
        let key = key.to_owned();
        self.blocking(move |me| {
            let users = me.0.store.users()?;
            let s = users.get(&key).ok_or_else(|| words::unused(&key))?;
            Ok(Listed {
                image: s.image.clone(),
                told: s.port.filter(|_| !s.parts.is_empty()),
                off: s.off,
                empty: s.parts.is_empty(),
            })
        })
        .await
    }

    /// The port on 127.0.0.1 for `key`: the one its projects were told, whoever holds it now. When there is none, the one
    /// it had, its engine's `own`, or a free one, whichever nothing else holds first. No two containers are given one port.
    ///
    /// # Errors
    /// The record's, or there is no free port.
    pub(crate) async fn port(&self, key: &str, own: u16) -> Result<u16, String> {
        let key = key.to_owned();
        self.blocking(move |me| {
            me.0.store.change(|users| {
                let others: Vec<u16> = users
                    .iter()
                    .filter(|(k, _)| **k != key)
                    .filter_map(|(_, s)| s.port)
                    .collect();
                let mine = users.get(&key);
                let had = mine.and_then(|s| s.port);
                if let Some(told) = had.filter(|_| mine.is_some_and(|s| !s.parts.is_empty())) {
                    return Ok(told);
                }
                let to_have = |p: &u16| !others.contains(p) && nobody_has(*p);
                let port = match had.into_iter().chain([own]).find(to_have) {
                    Some(port) => port,
                    None => {
                        doze_engine::ports::free_port().map_err(|e| format!("a free port: {e}"))?
                    }
                };
                if let Some(s) = users.get_mut(&key) {
                    s.port = Some(port);
                }
                Ok(port)
            })
        })
        .await
    }

    /// Whether `key` is off, for the next daemon too.
    ///
    /// # Errors
    /// The record's.
    pub(crate) async fn keep_off(&self, key: &str, off: bool) -> Result<(), String> {
        let key = key.to_owned();
        self.blocking(move |me| {
            me.0.store.change(|users| {
                if let Some(s) = users.get_mut(&key) {
                    s.off = off;
                }
                Ok(())
            })
        })
        .await
    }

    /// Takes `key` off the record, if nobody has a part of it.
    ///
    /// # Errors
    /// The record's.
    pub(crate) async fn drop_unused(&self, key: &str) -> Result<(), String> {
        let key = key.to_owned();
        self.blocking(move |me| {
            me.0.store.change(|users| {
                if users.get(&key).is_some_and(|s| s.parts.is_empty()) {
                    users.remove(&key);
                }
                Ok(())
            })
        })
        .await
    }
}

/// Whether `port` can be listened on.
pub(super) fn nobody_has(port: u16) -> bool {
    std::net::TcpListener::bind((doze_bind::LOOPBACK, port)).is_ok()
}

#[cfg(test)]
#[path = "listed_tests.rs"]
mod tests;
