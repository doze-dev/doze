//! What is wrong with a running instance, said by the process that knows it (protocol minor 6,
//! `doze_module_proto::msg::health`).
//!
//! A module's face asks for the channel in `plan`, with `Process { notify: true, .. }` on the process that will say
//! it (the instance process: for most modules the same binary in its serve mode). That process, once, at start:
//!
//! ```no_run
//! # async fn serve() {
//! use doze_module::health::{Condition, Fix, Reporter};
//! let health = Reporter::from_doze();
//! health.raise(
//!     Condition::bad("partition_offline", "2 partitions are offline")
//!         .detail("orders-0, orders-3: a flush failed. A restart reads the disk again.")
//!         .fix(Fix::Restart),
//! );
//! health.clear("partition_offline");
//! # }
//! ```
//!
//! The reporter keeps the current set and sends the whole set when it changes, changes within [`SETTLE`] of each
//! other sent once. It holds no timer while nothing changes. Not started by doze, started by a host older than minor 6,
//! or called outside a tokio runtime, it has no channel and every call does nothing. Raising a condition never
//! restarts, wakes or puts the instance to sleep: doze shows it (the note, Needs you, the app's overview and map,
//! `doze doctor`), and offers its fix.

use doze_module_proto::frame::{self, Kind};
pub use doze_module_proto::msg::health::{Condition, Fix, Level, Report};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

/// How long the reporter waits after a change for more before it sends the set.
pub const SETTLE: Duration = Duration::from_millis(250);

/// The instance process's side of its health channel. Cheap to clone; every clone is the same set.
#[derive(Debug, Clone, Default)]
pub struct Reporter {
    set: Option<Arc<watch::Sender<Vec<Condition>>>>,
}

impl Reporter {
    /// The reporter for the channel doze started this process with; one that does nothing when there is none. Call
    /// it once, early, inside the process's tokio runtime: on Unix it also points stdin at the null device, so nothing
    /// this process starts inherits the channel.
    pub fn from_doze() -> Reporter {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return Reporter::none();
        };
        let Ok(ch) = doze_os::channel::module_channel() else {
            return Reporter::none();
        };
        let (_, w) = ch.split();
        Reporter::over(&rt, w)
    }

    /// A reporter that sends nothing (a process run by hand, or a test).
    pub fn none() -> Reporter {
        Reporter::default()
    }

    /// A reporter writing to `w`, its sender a task on `rt`.
    fn over(rt: &tokio::runtime::Handle, w: doze_os::channel::Writer) -> Reporter {
        let (tx, rx) = watch::channel(Vec::new());
        rt.spawn(send(rx, w));
        Reporter {
            set: Some(Arc::new(tx)),
        }
    }

    /// Whether there is a channel to say anything on.
    pub fn connected(&self) -> bool {
        self.set.is_some()
    }

    /// Says `c` is wrong, in place of any condition with its id. The same condition again sends nothing.
    pub fn raise(&self, c: Condition) {
        let Some(set) = &self.set else { return };
        set.send_if_modified(|now| match now.iter_mut().find(|k| k.id == c.id) {
            Some(same) if *same == c => false,
            Some(k) => {
                *k = c;
                true
            }
            None => {
                now.push(c);
                true
            }
        });
    }

    /// Says the condition `id` is no longer wrong; nothing when it was not raised.
    pub fn clear(&self, id: &str) {
        let Some(set) = &self.set else { return };
        set.send_if_modified(|now| {
            let before = now.len();
            now.retain(|k| k.id != id);
            now.len() != before
        });
    }

    /// Raises `c` when `wrong`, else clears its id.
    pub fn set(&self, wrong: bool, c: Condition) {
        if wrong {
            self.raise(c);
        } else {
            self.clear(&c.id);
        }
    }

    /// The conditions raised now.
    pub fn current(&self) -> Vec<Condition> {
        self.set
            .as_ref()
            .map(|s| s.borrow().clone())
            .unwrap_or_default()
    }
}

/// Sends the set each time it changes, [`SETTLE`] after the change, until the reporter or the channel goes.
async fn send(mut rx: watch::Receiver<Vec<Condition>>, mut w: doze_os::channel::Writer) {
    while rx.changed().await.is_ok() {
        tokio::time::sleep(SETTLE).await;
        let report = Report {
            conditions: rx.borrow_and_update().clone(),
        };
        let Ok(body) = doze_module_proto::msg::encode(&report) else {
            continue;
        };
        let Ok(bytes) = frame::encode(0, Kind::Event, 0, &body, None) else {
            continue;
        };
        if w.write_all(&bytes).await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
#[path = "health_tests.rs"]
mod tests;
