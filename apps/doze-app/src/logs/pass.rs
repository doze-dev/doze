//! A new question asked of the whole log: one pass over the ring, which holds up to 100,000 lines. A short log is read
//! at once. A long one is read off the UI thread a step at a time, and the hub is let go between two steps, since the
//! window reads its rows and its stacks under the same lock. A newer question ends the pass before it.

use std::sync::Arc;
use std::time::Duration;

use doze_desk::page::logindex::LogIndex;
use doze_desk::{Hub, Journal, StackKey};
use gpui::{BackgroundExecutor, Context, Task};

use super::LogsView;
use crate::held;

/// How long after the last key the filter typed is looked for in a long log.
const TYPING: Duration = Duration::from_millis(100);
/// How long the hub is left to others between two steps.
const REST: Duration = Duration::from_millis(1);

/// How far a page has got with its first read of the log.
#[derive(Default)]
pub(super) enum Read {
    /// Nothing is read, and nothing said of it for a moment.
    #[default]
    Not,
    /// The same, with the wait until it is said.
    Soon(#[allow(dead_code, reason = "held so that it ends")] Task<()>),
    /// It takes longer than that.
    Slow,
    Done,
}

/// What reads the ring, off the UI thread or on it.
struct Pass {
    hub: Hub,
    key: StackKey,
    events: Arc<Journal>,
    index: LogIndex,
}

impl Pass {
    /// Reads on for one step; says whether lines are left.
    fn step(&mut self) -> bool {
        let (index, events) = (&mut self.index, &self.events);
        self.hub
            .with_logs(&self.key, |r| index.read_some(r, events))
            .unwrap_or(false)
    }

    /// Reads to the end. Dropped, it ends at its next rest.
    async fn finish(mut self, executor: BackgroundExecutor) -> LogIndex {
        while self.step() {
            executor.timer(REST).await;
        }
        self.index
    }
}

impl LogsView {
    /// Starts again for a new question.
    pub(crate) fn rebuild(&mut self, cx: &mut Context<Self>) {
        self.ask(Duration::ZERO, cx);
    }

    /// The filter box says something else: a long log is read once the keys rest.
    pub(super) fn typed(&mut self, cx: &mut Context<Self>) {
        self.ask(TYPING, cx);
    }

    fn ask(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.pass = None;
        self.stepping = None;
        self.hit = None;
        self.picked = None;
        let events = self.hub.stack(&self.key).map(|s| s.events);
        let mut pass = Pass {
            hub: self.hub.clone(),
            key: self.key.clone(),
            events: events.unwrap_or_default(),
            index: LogIndex::new(self.query()),
        };
        if !pass.step() {
            self.index = pass.index;
            self.read = Read::Done;
            self.settle(cx);
            return;
        }
        if matches!(self.read, Read::Not) {
            self.read = Read::Soon(held::after(cx, |v: &mut LogsView| v.read = Read::Slow));
        }
        self.pass = Some(cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            if !wait.is_zero() {
                executor.timer(wait).await;
            }
            let index = executor.spawn(pass.finish(executor.clone())).await;
            let _ = this.update(cx, |v, cx| v.found(index, cx));
        }));
        cx.notify();
    }

    /// The pass has read the ring: its lines are shown, with those that came since its last step.
    fn found(&mut self, index: LogIndex, cx: &mut Context<Self>) {
        self.pass = None;
        let old = std::mem::replace(&mut self.index, index);
        self.read = Read::Done;
        self.catch_up(cx);
        // Lines picked while the log was read stay picked where they stand now.
        self.picked = self.picked.and_then(|p| self.index.carried(&old, p));
        self.settle(cx);
        if let Some(back) = self.stepping.take() {
            self.step_hit(back, cx);
        }
    }
}
