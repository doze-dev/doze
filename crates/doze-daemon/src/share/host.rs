//! The shared containers this daemon runs, added and changed while it runs. A project that asks for a name nobody has yet
//! gets its container added beside the others, whose connections go on as they were: nothing of theirs is stopped, closed
//! or bound again.
//!
//! One thing at a time for one name, whoever asks. It is added in this order, and on a failure taken back in reverse:
//!
//! 1. the record (`listed.rs`), on the disk;
//! 2. its data and its gate, the list that is followed, the engine and the labels;
//! 3. its front, which takes connections.
//!
//! One whose settings change keeps its front, so nobody else can take its port meanwhile; the containers engine makes it
//! again when it sees that it was made from something else, with the volumes it had.
//!
//! A daemon that stopped anywhere after 1 goes on from the record when it starts: it brings every container on it in by
//! the same way, before it answers anybody.

use super::absent::Absent;
use super::judge::{Not, Verdict, Wanted};
use super::kept::Kept;
use super::maker::{Made, Maker};
use super::{Shares, words};
use crate::Daemon;
use crate::live::RunAs;
use doze_config::Instance;
use doze_control::ShareDiffers;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::OwnedMutexGuard;

/// What the daemon of the shared containers has besides what it knows of them.
#[derive(Debug)]
pub(crate) struct Host {
    maker: Box<dyn Maker>,
    /// One turn for each name.
    turns: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Host {
    pub(crate) fn new(maker: Box<dyn Maker>) -> Host {
        Host {
            maker,
            turns: Mutex::default(),
        }
    }

    /// How `i` is run. Nothing is made or started yet.
    pub(super) fn made(&self, i: &Instance, shares: &Shares) -> Result<Made, String> {
        self.maker.made(i, shares)
    }

    pub(super) async fn turn(&self, name: &str) -> OwnedMutexGuard<()> {
        let turn = crate::lock(&self.turns)
            .entry(name.to_owned())
            .or_default()
            .clone();
        turn.lock_owned().await
    }
}

/// Why a project does not get a container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum No {
    Differs(ShareDiffers),
    NotAUser(String),
    /// It cannot be had, in words.
    Why(String),
}

impl From<String> for No {
    fn from(why: String) -> No {
        No::Why(why)
    }
}

impl No {
    pub(super) fn of(no: Not, name: &str) -> No {
        match no {
            Not::AUser(why) => No::NotAUser(why),
            Not::Read(why) => No::Why(words::not_here(name, &why)),
        }
    }
}

/// The container `w` asks for here, and its project on the record; it is not woken.
///
/// # Errors
/// Why it cannot be had. Nothing of a first ask is left then, and one that was here is as it was.
pub(super) async fn joined(d: &Daemon, host: &Host, shares: &Shares, w: &Wanted) -> Result<(), No> {
    let _turn = host.turn(&w.name).await;
    // Whether there can be such a container, before anything is written or stopped.
    if let Some(s) = &w.settings {
        host.made(&s.instance(&w.name)?, shares)?;
    }
    let unread = |why: String| words::not_here(&w.name, &why);
    let entered = shares.enter(w).await.map_err(unread)?;
    let did = entered.map_err(|no| No::of(no, &w.name))?;
    let had = match &did {
        Verdict::Differs(differs) => return Err(No::Differs(differs.clone())),
        Verdict::New | Verdict::Same { .. } => bring(d, host, shares, &w.name).await,
        Verdict::Change { was, .. } => change(d, host, shares, &w.name, was).await,
    };
    let Err(why) = had else {
        return Ok(());
    };
    let changed = matches!(did, Verdict::Change { .. });
    if let Err(e) = shares.take_back(w, did).await {
        crate::say::say(format_args!("taking back {}: {e}", w.name));
    }
    if changed && let Err(e) = bring(d, host, shares, &w.name).await {
        crate::say::say(format_args!("the shared container {}: {e}", w.name));
    }
    Err(No::Why(words::not_here(&w.name, &why)))
}

/// What [`joined`] would say to `w`; nothing is changed.
///
/// # Errors
/// As [`joined`]'s.
pub(super) async fn would_join(
    d: &Daemon,
    host: &Host,
    shares: &Shares,
    w: &Wanted,
) -> Result<(), No> {
    let _turn = host.turn(&w.name).await;
    if let Some(s) = &w.settings {
        host.made(&s.instance(&w.name)?, shares)?;
    }
    let unread = |why: String| words::not_here(&w.name, &why);
    let would = shares.would(w).await.map_err(unread)?;
    if let Verdict::Differs(differs) = would.map_err(|no| No::of(no, &w.name))? {
        return Err(No::Differs(differs));
    }
    if d.engine().get(&w.name).is_none()
        && let Some(live) = d.inner.live.as_ref()
        && let names = live.front().zone().addressing()
        && let Some(port) = shares.would_be_taken(&w.name, names).await?
    {
        let why = taken(d, port).await;
        return Err(No::Why(words::not_here(&w.name, &why)));
    }
    Ok(())
}

/// What is needed to run `name` with `settings`.
struct Ready {
    inst: Instance,
    made: Made,
    /// On 127.0.0.1 too, beside its own address.
    beside: Option<u16>,
    off: bool,
}

async fn ready(d: &Daemon, host: &Host, shares: &Shares, name: &str) -> Result<Ready, String> {
    let Some(live) = d.inner.live.as_ref() else {
        return Err("this daemon cannot add containers".into());
    };
    let listed = shares
        .listed(name)
        .await?
        .ok_or_else(|| words::unknown(name))?;
    let mut inst = listed.settings.read()?.instance(name)?;
    let made = host.made(&inst, shares)?;
    let mut beside = None;
    if d.engine().get(name).is_none() {
        let names = live.front().zone().addressing();
        match shares.place(name, inst.port, names).await? {
            Ok(place) => (inst.port, beside) = (place.port, place.beside),
            // Nor is its name claimed, so it leads nowhere meanwhile.
            Err(port) => return Err(taken(d, port).await),
        }
    }
    Ok(Ready {
        inst,
        made,
        beside,
        off: listed.off,
    })
}

/// Has the container `name` of the record here, if it is not yet. While it is not, everybody sees why.
pub(super) async fn bring(
    d: &Daemon,
    host: &Host,
    shares: &Shares,
    name: &str,
) -> Result<(), String> {
    if d.engine().get(name).is_some() {
        return Ok(());
    }
    let brought = added(d, host, shares, name).await;
    let absent = brought.as_ref().err().map(|why| Absent {
        why: why.clone(),
        again: shares.readable(name),
    });
    shares.absent(name, absent);
    brought
}

async fn added(d: &Daemon, host: &Host, shares: &Shares, name: &str) -> Result<(), String> {
    let Ready {
        inst,
        made,
        beside,
        off,
    } = ready(d, host, shares, name).await?;
    let container = made.container;
    shares.put(name, made.data);
    if let Some(c) = &container {
        d.inner.containers.add(c.clone());
    }
    let run_as = RunAs {
        planner: made.planner,
        off,
        localhost: beside,
    };
    let added = crate::live::add_planned(d, inst, run_as).await;
    // The second port is only tried for, and something may have come since it was free.
    let has = |port: u16| {
        let front = d.inner.live.as_ref().map(crate::live::Live::front);
        front.is_some_and(|f| f.localhost(name).ends_with(&format!(":{port}")))
    };
    let lost = beside.filter(|port| added.is_ok() && !has(*port));
    let added = match lost {
        Some(port) => {
            crate::live::remove(d, name, false).await;
            Err(taken(d, port).await)
        }
        None => added,
    };
    if let Err(why) = added {
        d.inner.containers.remove(name);
        shares.take(name);
        return Err(why);
    }
    // Before anything can start on what an earlier daemon was stopped in the middle of deleting.
    if let Some(c) = &container {
        crate::resets_owed::finish_one(d, c).await;
    }
    // Its image pulled and the container made, while its first project still starts.
    if let Some(c) = container {
        crate::container::prepare_all(&[c]);
    }
    Ok(())
}

/// Has the container `name` run with what the record says now, and not with what it `was` made with.
async fn change(
    d: &Daemon,
    host: &Host,
    shares: &Shares,
    name: &str,
    was: &Kept,
) -> Result<(), String> {
    if d.engine().get(name).is_none() {
        return bring(d, host, shares, name).await;
    }
    let Ready { inst, made, .. } = ready(d, host, shares, name).await?;
    if was.read()?.instance(name)?.protocol != inst.protocol {
        // It listens in another way, so its front is made again too.
        let gone = crate::live::remove(d, name, false).await;
        if !gone.ok {
            return Err(gone.error);
        }
        return bring(d, host, shares, name).await;
    }
    let container = made.container;
    let run_as = RunAs {
        planner: made.planner,
        off: d.engine().get(name).is_some_and(|i| i.off),
        localhost: None,
    };
    let meanwhile = || {
        shares.put(name, made.data);
        if let Some(c) = &container {
            d.inner.containers.add(c.clone());
        }
    };
    crate::live::replace_planned(d, inst, run_as, meanwhile).await?;
    if let Some(c) = container {
        crate::container::prepare_all(&[c]);
    }
    Ok(())
}

/// Why a container whose `port` something else has is not here.
async fn taken(d: &Daemon, port: u16) -> String {
    let of = d.clone();
    let holder = d.heavy(move || crate::held::who(&of, port)).await;
    words::port_taken(port, holder.ok().flatten().as_deref())
}

/// How long until the containers that could not be brought are tried again.
const AGAIN: Duration = Duration::from_secs(2);

/// Every container of the record brought here, before the daemon answers anybody. One that cannot be is said, and tried
/// again when a project asks for it, and by itself.
pub(crate) async fn bring_all(d: &Daemon) {
    let (Some(host), Some(shares)) = (&d.inner.host, &d.inner.shares) else {
        return;
    };
    tokio::spawn(go_on(Arc::downgrade(&d.inner), shares.0.absent.subscribe()));
    let names = match shares.names().await {
        Ok(names) => names,
        Err(why) => {
            shares.began();
            return crate::say::say(format_args!("{why}"));
        }
    };
    for name in names {
        if let Err(why) = bring_one(d, host, shares, &name).await {
            crate::say::say(format_args!("the shared container {name}: {why}"));
        }
    }
    shares.began();
}

async fn bring_one(d: &Daemon, host: &Host, shares: &Shares, name: &str) -> Result<(), String> {
    let _turn = host.turn(name).await;
    match shares.listed(name).await {
        // Deleted meanwhile.
        Ok(None) => {
            shares.absent(name, None);
            Ok(())
        }
        _ => bring(d, host, shares, name).await,
    }
}

/// Tries those that are not here again and again, with each reason said once. It ends with the daemon.
async fn go_on(
    d: Weak<crate::Inner>,
    mut absent: tokio::sync::watch::Receiver<BTreeMap<String, Absent>>,
) {
    let waits = |all: &BTreeMap<String, Absent>| all.values().any(|a| a.again);
    while absent.wait_for(waits).await.is_ok() {
        tokio::time::sleep(AGAIN).await;
        let Some(d) = d.upgrade().map(|inner| Daemon {
            inner,
            limits: crate::Limits::default(),
        }) else {
            return;
        };
        let (Some(host), Some(shares)) = (&d.inner.host, &d.inner.shares) else {
            return;
        };
        let Some(_inside) = d.inner.door.enter() else {
            return;
        };
        let missing = absent.borrow().clone();
        for (name, said) in missing.into_iter().filter(|(_, a)| a.again) {
            match bring_one(&d, host, shares, &name).await {
                Ok(()) if d.engine().get(&name).is_some() => {
                    crate::say::say(format_args!("the shared container {name} is here again"));
                }
                Err(why) if why != said.why => {
                    crate::say::say(format_args!("the shared container {name}: {why}"));
                }
                _ => {}
            }
        }
    }
}

impl Daemon {
    /// This is the daemon of the shared containers: what is known of them, and what runs them. Before
    /// [`Daemon::serve`] and before it is cloned.
    #[must_use]
    pub(crate) fn sharing(mut self, shares: Shares, maker: Box<dyn Maker>) -> Daemon {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            let gates = inner.live.as_ref().map(|l| l.front().gates().clone());
            shares.attach(&inner.engine, &gates.unwrap_or_default());
            inner.shares = Some(shares);
            inner.host = Some(Host::new(maker));
        }
        self
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
