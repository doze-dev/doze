//! An idle sleep where something outside this engine sees uses that this one does not: a container, in which the
//! containers engine runs commands for whoever asks it (`docker exec`, an editor's terminal, `doze connect`). What this
//! engine counts, its own connections and dependants, then says when to ask, and that one answers: it puts the instance
//! to sleep, or says what uses it. Nothing here keeps a second count of those uses.
//!
//! Refused, the instance is held awake ([`Holder::Session`](crate::Holder::Session)) until the one who refused says that
//! a use has ended; its idle time then starts again, and at its end it is asked again. No timer runs meanwhile.

use crate::engine::Engine;
use crate::lifecycle::Now;
use crate::machine::Effect;
use crate::stack::{BoxFuture, Kind, Planner};
use std::sync::Arc;
use tokio::task::JoinHandle;

/// Something outside this engine that an instance is put to sleep through when it has been idle for its time.
pub trait Rest: Send + Sync + std::fmt::Debug {
    /// Puts it to sleep unless something uses it. `None`: it sleeps, or it cannot be asked (its stop then does what it
    /// always did). Asked once at a time.
    fn rest(&self) -> BoxFuture<'_, Option<InUse>>;
}

/// Why an instance was not put to sleep.
pub struct InUse {
    /// What uses it, as its row says it (`a command run in it has not ended`).
    pub by: String,
    /// Done once a use of it may have ended since it was asked.
    pub over: BoxFuture<'static, ()>,
}

impl std::fmt::Debug for InUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InUse").field("by", &self.by).finish()
    }
}

impl Engine {
    /// The instances whose idle sleep is asked of somebody else.
    pub(crate) fn asked_elsewhere(&self) -> Vec<(String, Arc<dyn Planner>)> {
        let stack = self.stack();
        let planned = stack.services.iter().filter_map(|s| match &s.kind {
            Kind::Planned(p) if p.rest().is_some() => Some((s.name.clone(), p.clone())),
            _ => None,
        });
        planned.collect()
    }

    /// Comes back once nobody is being asked whether `name` may sleep.
    pub async fn rested(&self, name: &str) {
        let mut changes = self.changes();
        while self.update(|c| c.m.resting(name)) {
            let tick = std::time::Duration::from_millis(100);
            let _ = tokio::time::timeout(tick, changes.changed()).await;
        }
    }

    /// Asks `planner` whether run `generation` of `name` may sleep, and stops it or leaves it by the answer. A task of
    /// its own: an answer is acted on whoever waits for it. Whether it was stopped.
    pub(crate) fn ask_to_rest(
        &self,
        name: String,
        generation: u64,
        planner: Arc<dyn Planner>,
    ) -> JoinHandle<bool> {
        let e = self.clone();
        tokio::spawn(async move {
            let used = match planner.rest() {
                Some(r) => r.rest().await,
                None => None,
            };
            let Some(used) = used else {
                let fx = e.update(|c| c.m.rested(&name, generation));
                let stopped = fx.iter().any(|f| matches!(f, Effect::StopUnit { .. }));
                for w in e.run(fx) {
                    let _ = w.await;
                }
                return stopped;
            };
            tracing::info!("\"{name}\" stays awake: {}", used.by);
            e.update(|c| c.m.not_rested(&name, generation, &used.by));
            doze_os::task::spawn(until_over(e, name, generation, used));
            false
        })
    }
}

/// Waits for the use that kept run `generation` of `name` awake, or for that run to end.
async fn until_over(e: Engine, name: String, generation: u64, used: InUse) {
    let mut changes = e.changes();
    let mut over = used.over;
    while e.update(|c| c.m.is_used(&name, generation)) {
        tokio::select! {
            () = &mut over => {
                e.update(|c| c.m.use_over(&name, generation, Now::current()));
                return;
            }
            r = changes.changed() => if r.is_err() { return },
        }
    }
}
