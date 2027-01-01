//! What a stack's awake containers use: their own memory and CPU, as the containers engine measures them. The process the
//! daemon runs for a container is doze's own (`doze __container`), a few megabytes whatever the container does, so its
//! figures are never shown for it.
//!
//! The engine is asked only when somebody asks this daemon (`meters.rs`: a status, a screen that watches, and
//! the reading for the ring), and only while a container of the stack is awake. It answers a quarter of a second
//! after it is asked, so nobody is made to wait for it who can have the last answer: a reading at most `FRESH` old
//! is given at once, and a new one is begun for the next who asks. The question is not a use of the containers, and
//! wakes nothing.

use super::ContainerPlanner;
use doze_order::Keyed;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Mutex as Turn;

/// How old an answer may be before the one who asks waits for a new one: a little over the unwatched reading's gap.
const FRESH: Duration = Duration::from_secs(35);
/// Asked again sooner than this, the last answer is the answer.
const AGAIN: Duration = Duration::from_millis(500);

/// What one container uses.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Usage {
    pub memory_bytes: u64,
    /// Percent of one CPU since the reading before; 0 in its first.
    pub cpu: f64,
}

/// One container in one of the engine's samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sampled {
    pub memory_bytes: u64,
    /// CPU time since it started.
    pub cpu_usec: u64,
}

/// One answer of the engine, by the container's id.
#[derive(Debug)]
struct Reading {
    at: Instant,
    raw: BTreeMap<String, Sampled>,
    used: BTreeMap<String, Usage>,
}

/// The last answer, and whether another is on its way.
#[derive(Debug, Default)]
pub struct Meters {
    last: std::sync::Mutex<Option<Arc<Reading>>>,
    asking: AtomicBool,
    turn: Turn<()>,
}

impl Meters {
    /// What each of `awake` uses, by its block's name; one the engine says nothing of is left out.
    pub(crate) async fn of(
        self: &Arc<Meters>,
        awake: &[Arc<ContainerPlanner>],
    ) -> BTreeMap<String, Usage> {
        let ids: BTreeMap<String, String> = awake
            .iter()
            .filter_map(|p| Some((p.want.block.clone(), p.id()?)))
            .keyed();
        let Some(socket) = awake.first().map(|p| p.socket.clone()) else {
            return BTreeMap::new();
        };
        if ids.is_empty() {
            return BTreeMap::new();
        }
        // One that woke after the last answer is not in it.
        let has = |r: &Reading| ids.values().all(|id| r.used.contains_key(id));
        let age = |r: &Reading| r.at.elapsed();
        let last = self.last();
        let kept = last.filter(|r| has(r) && age(r) < FRESH);
        let read = match kept {
            Some(r) => {
                if age(&r) >= AGAIN && !self.asking.swap(true, Ordering::SeqCst) {
                    let me = self.clone();
                    doze_os::task::spawn(async move {
                        me.ask(&socket).await;
                        me.asking.store(false, Ordering::SeqCst);
                    });
                }
                Some(r)
            }
            None => {
                let _turn = self.turn.lock().await;
                // Somebody before this one in the queue may have had it.
                match self.last().filter(|r| has(r) && age(r) < AGAIN) {
                    Some(r) => Some(r),
                    None => self.ask(&socket).await,
                }
            }
        };
        let Some(read) = read else {
            return BTreeMap::new();
        };
        ids.into_iter()
            .filter_map(|(block, id)| Some((block, *read.used.get(&id)?)))
            .keyed()
    }

    fn last(&self) -> Option<Arc<Reading>> {
        crate::lock(&self.last).clone()
    }

    async fn ask(&self, socket: &Path) -> Option<Arc<Reading>> {
        let socket = socket.to_owned();
        let raw = doze_os::task::apart("sample", move || super::engine::usage(&socket))
            .await
            .ok()??;
        let read = Arc::new(Reading::after(self.last().as_deref(), raw, Instant::now()));
        *crate::lock(&self.last) = Some(read.clone());
        Some(read)
    }
}

impl Reading {
    /// The reading `raw`, its CPU counted since `before`.
    fn after(before: Option<&Reading>, raw: BTreeMap<String, Sampled>, at: Instant) -> Reading {
        let used = raw
            .iter()
            .map(|(id, now)| {
                let was = before.and_then(|b| Some((b.at, b.raw.get(id)?)));
                let cpu = was.map_or(0.0, |(then, was)| {
                    let ran = Duration::from_micros(now.cpu_usec.saturating_sub(was.cpu_usec));
                    let took = at.saturating_duration_since(then).as_secs_f64();
                    if took > 0.0 {
                        ran.as_secs_f64() / took * 100.0
                    } else {
                        0.0
                    }
                });
                let memory_bytes = now.memory_bytes;
                (id.clone(), Usage { memory_bytes, cpu })
            })
            .keyed();
        Reading { at, raw, used }
    }
}

#[cfg(all(test, unix))]
#[path = "usage_tests.rs"]
mod tests;
