//! The shared containers this daemon runs, added and taken out while it runs. A project that asks for an image nobody
//! has yet gets its container added beside the others, whose connections go on as they were: nothing of theirs is
//! stopped, closed or bound again.
//!
//! One thing at a time for one image, whoever asks. It is added in this order, and on a failure taken back in reverse:
//!
//! 1. the record (`listed.rs`), on the disk;
//! 2. the parts, the list that is followed, the engine and the labels;
//! 3. its front, which takes connections;
//! 4. the part of the project that asked, once the container is awake (`parts.rs`).
//!
//! A daemon that stopped anywhere after 1 goes on from the record when it starts: it brings every container on it in by
//! the same way, before it answers anybody.

use super::listed::Entered;
use super::recipe::{Made, Maker};
use super::{Parts, words};
use crate::Daemon;
use doze_config::shared_image::SharedImage;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::sync::OwnedMutexGuard;

/// What the daemon of the shared containers has besides its parts.
#[derive(Debug)]
pub(crate) struct Host {
    maker: Box<dyn Maker>,
    /// One turn for each image.
    turns: Mutex<BTreeMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Host {
    pub(crate) fn new(maker: Box<dyn Maker>) -> Host {
        Host {
            maker,
            turns: Mutex::default(),
        }
    }

    pub(super) fn maker(&self) -> &dyn Maker {
        self.maker.as_ref()
    }

    async fn turn(&self, image: &str) -> OwnedMutexGuard<()> {
        let turn = crate::lock(&self.turns)
            .entry(image.to_owned())
            .or_default()
            .clone();
        turn.lock_owned().await
    }
}

/// The key of `image`'s container, with `who`'s part of it on the record and the container here; it is not woken.
///
/// # Errors
/// Why it cannot be had. Nothing of a first ask is left then.
pub(super) async fn joined(
    d: &Daemon,
    host: &Host,
    parts: &Parts,
    image: &SharedImage,
    who: (String, String),
) -> Result<String, String> {
    let _turn = host.turn(&image.to_string()).await;
    let numbers = host.maker.instance("asked", image)?;
    let numbers = numbers
        .container()
        .and_then(|c| c.per_stack.as_ref()?.numbers);
    let stack = who.0.clone();
    let entered: Entered = parts.enter(image, numbers, who).await?;
    if let Err(why) = bring(d, host, parts, &entered.key).await {
        if let Err(e) = parts.take_back(&entered, &stack).await {
            crate::say::say(format_args!("taking {image} off the record again: {e}"));
        }
        return Err(format!("the shared {image} could not be added: {why}"));
    }
    Ok(entered.key)
}

/// Has the container `key` of the record here, if it is not yet.
async fn bring(d: &Daemon, host: &Host, parts: &Parts, key: &str) -> Result<(), String> {
    if d.engine().get(key).is_some() {
        return Ok(());
    }
    let Some(live) = d.inner.live.as_ref() else {
        return Err("this daemon cannot add containers".into());
    };
    let listed = parts.listed(key).await?;
    let image = SharedImage::read(&listed.image)?;
    let mut inst = host.maker.instance(key, &image)?;
    // With an address of its own each has its engine's port; on 127.0.0.1 there is one of each.
    if live.front().zone().addressing() != doze_bind::Addressing::Own {
        inst.port = parts.port(key, inst.port).await?;
    }
    let Made {
        planner,
        container,
        sharing,
    } = host.maker.made(&inst, parts)?;
    parts.put(sharing);
    if let Some(c) = &container {
        d.inner.containers.add(c.clone());
    }
    let run_as = crate::live::RunAs {
        planner,
        off: listed.off,
    };
    if let Err(why) = crate::live::add_planned(d, inst, run_as).await {
        d.inner.containers.remove(key);
        parts.take(key);
        return Err(why);
    }
    // Its image pulled and the container made, while its first project still starts.
    if let Some(c) = container {
        crate::container::prepare_all(&[c]);
    }
    Ok(())
}

/// Every container of the record brought here, before the daemon answers anybody. One that cannot be is said, and tried
/// again when a project asks for it.
pub(crate) async fn bring_all(d: &Daemon) {
    let (Some(host), Some(parts)) = (&d.inner.host, &d.inner.parts) else {
        return;
    };
    let keys = match parts.keys().await {
        Ok(keys) => keys,
        Err(why) => return crate::say::say(format_args!("{why}")),
    };
    for key in keys {
        let _turn = match parts.listed(&key).await {
            Ok(l) => host.turn(&l.image).await,
            Err(_) => continue,
        };
        if let Err(why) = bring(d, host, parts, &key).await {
            crate::say::say(format_args!("the shared {key}: {why}"));
            continue;
        }
        if let Err(why) = let_go(d, parts, &key).await {
            crate::say::say(format_args!("the shared {key}: {why}"));
        }
    }
}

/// After a project let its part of `key` go: the container goes too when it was the last one. Its volume stays, empty of
/// every project's data, and is used again if the image is asked for again.
///
/// # Errors
/// Why it is still there; it is tried again when the daemon starts.
pub(super) async fn unused(
    d: &Daemon,
    host: &Host,
    parts: &Parts,
    image: &SharedImage,
    key: &str,
) -> Result<(), String> {
    let _turn = host.turn(&image.to_string()).await;
    let_go(d, parts, key).await
}

/// Takes `key` out of the daemon, the engine and the record, in this order, if nobody has a part of it.
async fn let_go(d: &Daemon, parts: &Parts, key: &str) -> Result<(), String> {
    match parts.listed(key).await {
        Ok(l) if l.empty => {}
        // Asked for again meanwhile, or gone already.
        _ => return Ok(()),
    }
    let gone = crate::live::remove(d, key, false).await;
    if !gone.ok {
        return Err(gone.error);
    }
    let container = d.inner.containers.of_block(key);
    d.inner.containers.remove(key);
    parts.take(key);
    if let Some(c) = container {
        d.heavy(move || c.remove_there()).await??;
    }
    parts.drop_unused(key).await
}

impl Daemon {
    /// This is the daemon of the shared containers: their parts, and what they are made of. Before
    /// [`Daemon::serve`] and before it is cloned.
    #[must_use]
    pub(crate) fn sharing(mut self, parts: Parts, maker: Box<dyn Maker>) -> Daemon {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            parts.attach(&inner.engine, &inner.door);
            inner.parts = Some(parts);
            inner.host = Some(Host::new(maker));
        }
        self
    }

    /// The instance a person means by `said` here: in the daemon of the shared containers one is also named by its image.
    pub(crate) async fn meant(&self, said: &str) -> String {
        if let Some(parts) = &self.inner.parts
            && self.engine().get(said).is_none()
            && let Ok(image) = SharedImage::read(said)
            && let Ok(key) = parts.key_of(&image).await
        {
            return key;
        }
        said.to_owned()
    }

    /// Why nothing wakes `key`, when it is off.
    pub(super) fn off_said(&self, key: &str, image: &SharedImage) -> Option<String> {
        let off = self.engine().get(key).is_some_and(|i| i.off);
        off.then(|| words::off(&image.to_string()))
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
