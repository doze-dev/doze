//! Which containers are shared, on the record: one goes on with the first project that asks for its image, and off with
//! the last one that lets its part go.

use super::ask::{Asker, Room, join};
use super::parts::Parts;
use super::store::{Shared, Users};
use super::{key, words};
use crate::random::hex as random;
use doze_bind::Addressing;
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
                off: s.off,
                empty: s.parts.is_empty(),
            })
        })
        .await
    }

    /// Where `key` listens, on the record from now on ([`place`]); or the port that its projects were told and something
    /// else has, and nothing is changed then.
    ///
    /// # Errors
    /// The record's, or there is no free port.
    pub(crate) async fn place(
        &self,
        key: &str,
        own: u16,
        addressing: Addressing,
    ) -> Result<Result<Place, u16>, String> {
        let key = key.to_owned();
        self.blocking(move |me| {
            me.0.store.change(|users| {
                let place = place(users, &key, own, addressing)?;
                if let Some(busy) = place.told.iter().find(|p| !nobody_has(**p)) {
                    return Ok(Err(*busy));
                }
                if let Some(s) = users.get_mut(&key) {
                    (s.port, s.named) = (place.record.0, place.record.1);
                }
                Ok(Ok(place))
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

/// Where a container listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// At its own address, or on 127.0.0.1.
    pub port: u16,
    /// On 127.0.0.1 too, beside that.
    pub beside: Option<u16>,
    /// The ports on 127.0.0.1 that its projects were told, here or by a name that leads here now.
    told: Vec<u16>,
    /// What the record says from now on: the port on 127.0.0.1, and the one at the name.
    record: (Option<u16>, Option<u16>),
}

/// Where `key` listens. What its projects were told stays for as long as there is one, because an app that is awake goes
/// on asking there; with nobody told, its engine's `own` port or a free one.
///
/// | names | listens at | and beside it on 127.0.0.1 |
/// |---|---|---|
/// | with addresses of their own | the port told with the name, or `own` | the port told there |
/// | that all lead to 127.0.0.1 | the port told with the name, or the one told there | the one told there, when another |
/// | off | the port told there | |
fn place(users: &Users, key: &str, own: u16, addressing: Addressing) -> Result<Place, String> {
    let mine = users.get(key);
    let kept =
        |port: fn(&Shared) -> Option<u16>| mine.filter(|s| !s.parts.is_empty()).and_then(port);
    let (told, named) = (kept(|s| s.port), kept(|s| s.named));
    let choose = || {
        let others: Vec<u16> = users
            .iter()
            .filter(|(k, _)| *k != key)
            .flat_map(|(_, s)| {
                let named = s.named.filter(|_| addressing == Addressing::Shared);
                [s.port, named]
            })
            .flatten()
            .collect();
        let had = mine.and_then(|s| s.port);
        match had
            .into_iter()
            .chain([own])
            .find(|p| !others.contains(p) && nobody_has(*p))
        {
            Some(port) => Ok(port),
            None => doze_engine::ports::free_port().map_err(|e| format!("a free port: {e}")),
        }
    };
    Ok(match addressing {
        Addressing::Own => {
            let port = named.unwrap_or(own);
            Place {
                port,
                beside: told,
                told: told.into_iter().collect(),
                record: (told, Some(port)),
            }
        }
        Addressing::Shared => {
            let port = match named.or(told) {
                Some(port) => port,
                None => choose()?,
            };
            Place {
                port,
                beside: told.filter(|p| *p != port),
                told: named.into_iter().chain(told).collect(),
                record: (told.or(Some(port)), Some(port)),
            }
        }
        Addressing::Off => {
            let port = match told {
                Some(port) => port,
                None => choose()?,
            };
            Place {
                port,
                beside: None,
                told: told.into_iter().collect(),
                record: (Some(port), named),
            }
        }
    })
}

/// Whether `port` can be listened on.
fn nobody_has(port: u16) -> bool {
    std::net::TcpListener::bind((doze_bind::LOOPBACK, port)).is_ok()
}

#[cfg(test)]
#[path = "listed_tests.rs"]
mod tests;
