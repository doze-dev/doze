//! What the record says of a container, changed in one place each: a project's ask, its port, off, and gone.

use super::judge::{Not, Verdict, Wanted, judge, undo};
use super::kept::Kept;
use super::shares::Shares;
use super::store::Users;
use super::{project, words};
use doze_bind::Addressing;
use doze_config::SharedSettings;
use doze_control::ShareProject;
use doze_fs::fs::Fs;

/// What the record says of one container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Listed {
    pub settings: Kept,
    pub off: bool,
    /// Who uses it, less those whose folder is gone.
    pub projects: Vec<ShareProject>,
}

impl<F: Fs> Shares<F> {
    /// What `w` gets, on the record from now on.
    ///
    /// # Errors
    /// The record's; [`Not`] inside.
    pub(super) async fn enter(&self, w: &Wanted) -> Result<Result<Verdict, Not>, String> {
        let w = w.clone();
        let entered = self
            .blocking(move |me| {
                me.0.store
                    .change(|users| Ok(judge(users, &w, &project::gone)))
            })
            .await;
        self.moved();
        entered
    }

    /// What `w` would get; the record is as it was.
    ///
    /// # Errors
    /// The record's.
    pub(super) async fn would(&self, w: &Wanted) -> Result<Result<Verdict, Not>, String> {
        let w = w.clone();
        self.blocking(move |me| {
            let mut users = (*me.0.store.users()?).clone();
            Ok(judge(&mut users, &w, &project::gone))
        })
        .await
    }

    /// The port that `name`'s projects were told and something else has, if it could not be brought here now.
    ///
    /// # Errors
    /// The record's.
    pub(super) async fn would_be_taken(
        &self,
        name: &str,
        addressing: Addressing,
    ) -> Result<Option<u16>, String> {
        let name = name.to_owned();
        self.blocking(move |me| {
            let users = me.0.store.users()?;
            let settings = users.get(&name).and_then(|s| s.settings.read().ok());
            let own = settings.map_or(0, SharedSettings::port);
            let main = place(&users, &name, own, addressing)?;
            if let Some(busy) = main.busy() {
                return Ok(Some(busy));
            }
            let beside = settings.map(SharedSettings::ports).unwrap_or_default();
            let ports = (main.port, beside);
            super::placed_ports::busy(&users, &name, ports, addressing)
        })
        .await
    }

    /// Takes back what [`Shares::enter`] did.
    ///
    /// # Errors
    /// The record's.
    pub(super) async fn take_back(&self, w: &Wanted, did: Verdict) -> Result<(), String> {
        let w = w.clone();
        self.blocking(move |me| {
            me.0.store.change(|users| {
                undo(users, &w, &did);
                Ok(())
            })
        })
        .await
    }

    /// Every container's name.
    ///
    /// # Errors
    /// The record cannot be read.
    pub(crate) async fn names(&self) -> Result<Vec<String>, String> {
        self.blocking(|me| Ok(me.0.store.users()?.keys().cloned().collect()))
            .await
    }

    /// What the record says of `name`; `None`: nothing.
    ///
    /// # Errors
    /// The record cannot be read.
    pub(super) async fn listed(&self, name: &str) -> Result<Option<Listed>, String> {
        let name = name.to_owned();
        self.blocking(move |me| {
            let users = me.0.store.users()?;
            Ok(users.get(&name).map(|s| Listed {
                settings: s.settings.clone(),
                off: s.off,
                projects: s.users(),
            }))
        })
        .await
    }

    /// Where `name` listens, on the record from now on ([`place`]); or the port that its projects were told and
    /// something else has, and nothing is changed then.
    ///
    /// # Errors
    /// The record's, or there is no free port.
    pub(crate) async fn place(
        &self,
        name: &str,
        own: u16,
        addressing: Addressing,
    ) -> Result<Result<Place, u16>, String> {
        let name = name.to_owned();
        self.blocking(move |me| {
            me.0.store.change(|users| {
                let place = place(users, &name, own, addressing)?;
                if let Some(busy) = place.busy() {
                    return Ok(Err(busy));
                }
                if let Some(s) = users.get_mut(&name) {
                    (s.port, s.named) = (place.record.0, place.record.1);
                }
                Ok(Ok(place))
            })
        })
        .await
    }

    /// How the project in the folder `dir` was told to reach `name` when it started: at the port on 127.0.0.1, or not.
    pub(super) fn told_port(&self, name: &str, dir: &str) -> bool {
        self.of(name, |s| s.by_port.contains(dir))
            .unwrap_or_default()
    }

    /// The project in the folder `dir` is told that port from now on, or the name.
    ///
    /// # Errors
    /// The record's.
    pub(super) async fn tell_port(
        &self,
        name: &str,
        dir: String,
        by_port: bool,
    ) -> Result<(), String> {
        let name = name.to_owned();
        self.blocking(move |me| {
            me.0.store.change(|users| {
                if let Some(s) = users.get_mut(&name) {
                    match by_port {
                        true => s.by_port.insert(dir),
                        false => s.by_port.remove(&dir),
                    };
                }
                Ok(())
            })
        })
        .await
    }

    /// The port on 127.0.0.1 that `name` gets beside its own address, on the record from now on; `own` is its settings'.
    ///
    /// # Errors
    /// The record's, or there is no free port.
    pub(super) async fn beside(&self, name: &str, own: u16) -> Result<u16, String> {
        let name = name.to_owned();
        self.blocking(move |me| {
            me.0.store.change(|users| {
                let port = choose(users, &name, own, Addressing::Own)?;
                if let Some(s) = users.get_mut(&name) {
                    s.port = Some(port);
                }
                Ok(port)
            })
        })
        .await
    }

    /// Whether the record has `name` turned off.
    pub(crate) fn is_off(&self, name: &str) -> bool {
        self.of(name, |s| s.off).unwrap_or_default()
    }

    /// Whether `name` is off, for the next daemon too.
    ///
    /// # Errors
    /// The record's.
    pub(crate) async fn keep_off(&self, name: &str, off: bool) -> Result<(), String> {
        let name = name.to_owned();
        self.blocking(move |me| {
            me.0.store.change(|users| {
                if let Some(s) = users.get_mut(&name) {
                    s.off = off;
                }
                Ok(())
            })
        })
        .await
    }

    /// The project uses `names` and no other from now on. Nothing is stopped or deleted, and nothing is added.
    ///
    /// # Errors
    /// The record's.
    pub(crate) async fn keep(
        &self,
        project: ShareProject,
        names: Vec<String>,
    ) -> Result<(), String> {
        let kept = self
            .blocking(move |me| {
                me.0.store.change(|users| {
                    for (name, s) in users.iter_mut().filter(|(n, _)| !names.contains(n)) {
                        let had = s.projects.len();
                        s.projects.retain(|p| p.dir != project.dir);
                        if s.projects.len() < had {
                            tracing::debug!(container = %name, project = %project.name, "let go");
                        }
                    }
                    Ok(())
                })
            })
            .await;
        self.moved();
        kept
    }

    /// Takes `name` off the record, whose projects in the folders `release` a person let go of.
    ///
    /// # Errors
    /// A project uses it, or the record's.
    pub(crate) async fn drop_unused(&self, name: &str, release: &[String]) -> Result<(), String> {
        let (name, release) = (name.to_owned(), release.to_vec());
        self.blocking(move |me| {
            me.0.store.change(|users| {
                if let Some(s) = users.get_mut(&name) {
                    s.projects
                        .retain(|p| !project::gone(&p.dir) && !project::released(p, &release));
                    if !s.projects.is_empty() {
                        return Err(words::in_use(&name, &s.projects));
                    }
                    users.remove(&name);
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
    pub(super) told: Vec<u16>,
    /// What the record says from now on: the port on 127.0.0.1, and the one at the name.
    pub(super) record: (Option<u16>, Option<u16>),
}

impl Place {
    /// One of the ports that its projects were told, which something else has.
    pub(super) fn busy(&self) -> Option<u16> {
        self.told.iter().copied().find(|p| !nobody_has(*p))
    }
}

/// Where `key` listens, by [`table`].
pub(super) fn place(
    users: &Users,
    key: &str,
    own: u16,
    addressing: Addressing,
) -> Result<Place, String> {
    if own == 0 {
        // Without a `port` nobody connects to it: it listens nowhere, whatever a record of before says.
        return Ok(Place {
            port: 0,
            beside: None,
            told: Vec::new(),
            record: (None, None),
        });
    }
    let mine = users.get(key).filter(|s| !s.projects.is_empty());
    let told = (mine.and_then(|s| s.port), mine.and_then(|s| s.named));
    table(told, own, addressing, || {
        choose(users, key, own, addressing)
    })
}

/// Where a port listens: `told` is what its projects were told on 127.0.0.1, and at the name. That stays for as long as there
/// is a project, because an app that is awake goes on asking there; with nobody told, its settings' `own` port or one
/// that is free on 127.0.0.1 (`choose`).
///
/// | names | listens at | and beside it on 127.0.0.1 |
/// |---|---|---|
/// | with addresses of their own | the port told with the name, or `own` | the port told there |
/// | that all lead to 127.0.0.1 | the port told with the name, or the one told there | the one told there, when another |
/// | off | the port told there | |
pub(super) fn table(
    (told, named): (Option<u16>, Option<u16>),
    own: u16,
    addressing: Addressing,
    choose: impl FnOnce() -> Result<u16, String>,
) -> Result<Place, String> {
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

/// A port on 127.0.0.1 for `key` that nobody was told: the one it had, its settings' `own`, or a free one.
fn choose(users: &Users, key: &str, own: u16, addressing: Addressing) -> Result<u16, String> {
    let others: Vec<u16> = users
        .iter()
        .filter(|(k, _)| *k != key)
        .flat_map(|(_, s)| {
            let named = s.at_name().filter(|_| addressing == Addressing::Shared);
            s.on_loopback().chain(named)
        })
        .collect();
    let had = users.get(key).and_then(|s| s.port);
    match had
        .into_iter()
        .chain([own])
        .find(|p| !others.contains(p) && nobody_has(*p))
    {
        Some(port) => Ok(port),
        None => doze_engine::ports::free_port().map_err(|e| format!("a free port: {e}")),
    }
}

/// Whether `port` can be listened on.
pub(super) fn nobody_has(port: u16) -> bool {
    std::net::TcpListener::bind((doze_bind::LOOPBACK, port)).is_ok()
}

#[cfg(test)]
#[path = "listed_tests.rs"]
mod tests;
