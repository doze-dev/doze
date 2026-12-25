//! New data in a shared container: nobody connects to it before the projects that knew the old data have stopped what
//! uses it, so that no app writes into an empty database before its project's tasks have run (docs/port/containers/shared.md).
//!
//! Each time a start of the container is over, and before anybody who waits for that hears so, its data is looked at. That is
//! also so when it is not ready in its time: it runs on, and takes connections from then on.
//!
//! | the record's data | the container's | then |
//! |---|---|---|
//! | none | any | written down; nobody can know other data, so nobody is waited for |
//! | the same | | as it was |
//! | another | | the gate is shut, which ends every connection; the new one is written down with nobody's answer; then it is sent on the `instances` streams |
//! | any | cannot be told, or not written down | the gate is shut, and it is tried again until it can be |
//!
//! It opens when every project that uses it and is connected has said `share.quiet` for this data, or after
//! [`Limits::answer`](super::Limits). Right after the daemon's own start those that are not connected are waited for too,
//! for [`Limits::start`](super::Limits): they were, a moment ago. What was answered is on the record, so a daemon that is
//! killed anywhere here goes on where it was.

use super::shares::{Here, Inner, Shares};
use super::store::{Shared, Shut};
use super::words;
use crate::gate::Turn;
use doze_control::ShareProject;
use doze_engine::events::Kind;
use doze_fs::fs::Fs;
use std::collections::BTreeMap;
use std::sync::{Arc, Weak};
use std::time::Instant;

/// The projects still waited for.
fn waited_for(
    shared: &Shared,
    connected: &BTreeMap<String, usize>,
    starting: bool,
) -> Vec<ShareProject> {
    let Some(Shut { quiet }) = &shared.shut else {
        return Vec::new();
    };
    let there = |p: &&ShareProject| starting || connected.contains_key(&p.dir);
    shared
        .projects
        .iter()
        .filter(|p| !quiet.contains(&p.dir))
        .filter(there)
        .cloned()
        .collect()
}

impl<F: Fs> Shares<F> {
    /// The container `id` of `name` is about to start. When it is another than the last time, whoever is connected is
    /// connected to that one, and does not reach this one.
    pub(crate) fn starts(&self, name: &str, id: String) {
        let here = crate::read(&self.0.here).get(name).cloned();
        if here.is_some_and(|h| std::mem::replace(&mut *crate::lock(&h.made), id.clone()) != id) {
            self.gates().another(name);
        }
    }

    /// `name` runs, ready or late, and connections may go through to it as soon as this comes back: its gate is shut then, or
    /// its data is the one everybody knows.
    pub(crate) async fn started(&self, name: &str) {
        let Some(here) = crate::read(&self.0.here).get(name).cloned() else {
            return;
        };
        if let Err(why) = self.look(name, &here).await {
            crate::say::say(format_args!("{}", words::no_data(name, &why)));
            doze_os::task::spawn(look_again(
                Arc::downgrade(&self.0),
                name.to_owned(),
                Arc::downgrade(&here),
            ));
        }
    }

    async fn look(&self, name: &str, here: &Here) -> Result<(), String> {
        let _one = here.look.lock().await;
        let looked = self.looked(name, here).await;
        if looked.is_err() {
            self.gates().shut(name);
        }
        *crate::lock(&here.unknown) = looked.clone().err();
        looked
    }

    async fn looked(&self, name: &str, here: &Here) -> Result<(), String> {
        let data = here.data.clone();
        let now = self.blocking(move |_| data.data()).await?;
        let of = name.to_owned();
        let known = self
            .blocking(move |me| {
                let users = me.0.store.users()?;
                let shared = users.get(&of).ok_or_else(|| words::unknown(&of))?;
                Ok((shared.data.clone(), shared.shut.is_some()))
            })
            .await?;
        let (known, shut) = known;
        let first = known.is_empty();
        if !first && known != now {
            self.gates().shut(name);
        }
        if known != now {
            self.write_down(name, now.clone(), first).await?;
        }
        if first || (known == now && !shut) {
            // It may be shut because this could not be told the last time.
            let gates = self.gates();
            if let Some(turn) = gates.turn(name) {
                gates.open(name, turn);
            }
        } else {
            self.wait_for_quiet(name);
        }
        Ok(())
    }

    /// `data` on the record, and then to everybody who watches.
    async fn write_down(&self, name: &str, data: String, first: bool) -> Result<(), String> {
        let of = name.to_owned();
        self.blocking(move |me| {
            me.0.store.change(|users| {
                if let Some(s) = users.get_mut(&of) {
                    s.data = data;
                    s.shut = (!first).then(Shut::default);
                }
                Ok(())
            })
        })
        .await?;
        if !first {
            self.tell(name, Kind::ShareNew, "");
        }
        self.moved();
        Ok(())
    }

    /// `project` has stopped what uses `name`, for `data`. An answer for other data, or by one that does not use it,
    /// says nothing.
    ///
    /// # Errors
    /// The record's.
    pub(crate) async fn quiet(
        &self,
        project: ShareProject,
        name: String,
        data: String,
    ) -> Result<(), String> {
        let done = self
            .blocking(move |me| {
                me.0.store.change(|users| {
                    if let Some(s) = users.get_mut(&name)
                        && s.data == data
                        && s.used_by(&project.dir)
                        && let Some(Shut { quiet }) = &mut s.shut
                    {
                        quiet.insert(project.dir);
                    }
                    Ok(())
                })
            })
            .await;
        self.moved();
        done
    }

    /// Whom `name` waits for before anybody is let in.
    pub(crate) fn waits_for(&self, name: &str) -> Vec<ShareProject> {
        let connected = self.0.connected.borrow().clone();
        self.of(name, |s| waited_for(s, &connected, self.starting()))
            .unwrap_or_default()
    }

    fn starting(&self) -> bool {
        self.0
            .began
            .get()
            .is_none_or(|b| b.elapsed() < self.0.limits.start)
    }

    /// Why nobody is let in to `name`.
    pub(super) fn why_shut(&self, name: &str) -> String {
        let here = crate::read(&self.0.here).get(name).cloned();
        if let Some(here) = here {
            if let Some(why) = crate::lock(&here.unknown).as_ref() {
                return words::no_data(name, why);
            }
            if let Some(why) = crate::lock(&here.unwritten).as_ref() {
                return words::not_opened(name, why);
            }
        }
        words::waits(name, &self.waits_for(name))
    }

    /// Why `name` could not be opened, or `None` once it was; whether that is another reason than before.
    fn unopened(&self, name: &str, why: Option<&str>) -> bool {
        let here = crate::read(&self.0.here).get(name).cloned();
        here.is_some_and(|h| {
            let mut had = crate::lock(&h.unwritten);
            let new = had.as_deref() != why;
            *had = why.map(str::to_owned);
            new
        })
    }

    /// Opens the gate of `name`, as it is shut now, when nobody is waited for any more.
    pub(super) fn wait_for_quiet(&self, name: &str) {
        if let Some(turn) = self.gates().turn(name) {
            doze_os::task::spawn(opens(Arc::downgrade(&self.0), name.to_owned(), turn));
        }
    }
}

/// Weakly: a daemon that ended opens nothing.
async fn opens<F: Fs>(of: Weak<Inner<F>>, name: String, turn: Turn) {
    let from = Instant::now();
    let Some(data) = of.upgrade().map(|s| Shares(s).data(&name)) else {
        return;
    };
    loop {
        let Some(me) = of.upgrade().map(Shares) else {
            return;
        };
        // Before the look, so nothing that comes after it is missed.
        let (mut moves, mut connected) = (me.0.moves.subscribe(), me.0.connected.subscribe());
        if me.gates().turn(&name) != Some(turn) || me.data(&name) != data {
            return;
        }
        let (limits, waits) = (me.0.limits, me.waits_for(&name));
        let mut next = limits.answer.saturating_sub(from.elapsed());
        if waits.is_empty() || next.is_zero() {
            match me.open(&name, &data, turn).await {
                Ok(()) => {
                    me.unopened(&name, None);
                    if !waits.is_empty() {
                        me.tell(&name, Kind::ShareLate, &words::projects(&waits));
                    }
                    return;
                }
                Err(why) => {
                    if me.unopened(&name, Some(&why)) {
                        crate::say::say(format_args!("{}", words::not_opened(&name, &why)));
                    }
                    next = limits.again;
                }
            }
        } else if let Some(began) = me.0.began.get()
            && let left = limits.start.saturating_sub(began.elapsed())
            && !left.is_zero()
        {
            next = next.min(left);
        }
        drop(me);
        tokio::select! {
            () = tokio::time::sleep(next) => {}
            _ = moves.changed() => {}
            _ = connected.changed() => {}
        }
    }
}

impl<F: Fs> Shares<F> {
    async fn open(&self, name: &str, data: &str, turn: Turn) -> Result<(), String> {
        let (of, data) = (name.to_owned(), data.to_owned());
        self.blocking(move |me| {
            me.0.store.change(|users| {
                if let Some(s) = users.get_mut(&of).filter(|s| s.data == data) {
                    s.shut = None;
                }
                Ok(())
            })
        })
        .await?;
        self.gates().open(name, turn);
        self.nudge();
        Ok(())
    }
}

/// Tries to tell which data `name` has, until that is known or another container has its place.
async fn look_again<F: Fs>(of: Weak<Inner<F>>, name: String, here: Weak<Here>) {
    loop {
        let Some(again) = of.upgrade().map(|s| s.limits.again) else {
            return;
        };
        tokio::time::sleep(again).await;
        let (Some(me), Some(here)) = (of.upgrade().map(Shares), here.upgrade()) else {
            return;
        };
        if crate::lock(&here.unknown).is_none() || me.look(&name, &here).await.is_ok() {
            return;
        }
    }
}

#[cfg(all(test, unix))]
#[path = "fresh_tests.rs"]
mod tests;
