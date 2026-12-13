//! A booted instance's health report, read as the core reads it: each plan process with `notify` gets its channel,
//! and its reports go through `doze_engine::health::read` (the limits, the settling). A module's test raises a
//! condition the way its users would meet it (a fault injected, a disk filled) and waits for it here:
//!
//! ```no_run
//! # async fn t(booted: doze_module_test::Booted) -> Result<(), String> {
//! use std::time::Duration;
//! let now = booted
//!     .health()
//!     .wait(|c| c.iter().any(|c| c.id == "partition_offline"), Duration::from_secs(10))
//!     .await?;
//! # Ok(()) }
//! ```

use doze_module_proto::msg::health::{self, Condition};
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::sync::watch;

/// The conditions a plan's processes reported, each process's latest set.
#[derive(Debug)]
pub struct Health {
    sets: watch::Receiver<BTreeMap<String, Vec<Condition>>>,
    readers: Vec<tokio::task::JoinHandle<()>>,
}

impl Health {
    /// Reads each channel on a task of its own until its process ends (or this is dropped).
    pub(crate) fn read(channels: Vec<doze_engine::health::Channel>) -> Health {
        let (tx, sets) = watch::channel(BTreeMap::new());
        let readers = channels
            .into_iter()
            .map(|ch| {
                let (tx, from) = (tx.clone(), ch.process.clone());
                tokio::spawn(doze_engine::health::read(ch, move |set| {
                    tx.send_modify(|all| {
                        all.insert(from.clone(), set);
                    });
                }))
            })
            .collect();
        Health { sets, readers }
    }

    /// Every process's conditions now, worst first.
    pub fn now(&self) -> Vec<Condition> {
        let mut all: Vec<Condition> = self.sets.borrow().values().flatten().cloned().collect();
        health::sort(&mut all);
        all
    }

    /// Waits until the conditions satisfy `pred` (checked at once, then on each report), within `limit`; they are
    /// returned, or what they were when the time ran out.
    pub async fn wait(
        &self,
        pred: impl Fn(&[Condition]) -> bool,
        limit: Duration,
    ) -> Result<Vec<Condition>, String> {
        let mut rx = self.sets.clone();
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            let now = self.now();
            if pred(&now) {
                return Ok(now);
            }
            match tokio::time::timeout_at(deadline, rx.changed()).await {
                Ok(Ok(())) => {}
                _ => {
                    return Err(format!(
                        "not reported within {limit:?}; the conditions are {now:?}"
                    ));
                }
            }
        }
    }
}

impl Drop for Health {
    fn drop(&mut self) {
        for r in &self.readers {
            r.abort();
        }
    }
}
