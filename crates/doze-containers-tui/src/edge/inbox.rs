//! Where everything that happens waits for the loop. Keys wait on a way of their own and are looked at first, and a
//! container that writes faster than its log is drawn does not fill the memory: of each log at most the lines that a
//! log keeps wait here, the oldest are let go, and how many is said.

use crate::msg::Msg;
use doze_containers_view::logs::KEPT;
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The least time between two frames that only new log lines ask for: more often nobody can read them.
const PACE: Duration = Duration::from_millis(33);
/// The most that the waiting lines of one log weigh, in bytes: a few very long lines are as bad as many.
const WEIGHT: usize = 8 << 20;

/// What waits.
#[derive(Debug, Default)]
struct Waiting {
    /// What was typed.
    keys: VecDeque<Msg>,
    /// Everything else, in the order it came; the lines of one log that follow each other are one message.
    rest: VecDeque<Msg>,
    /// How many of `rest` are not lines of a log.
    others: usize,
    /// What the last message of each log weighs.
    weights: Vec<(String, usize)>,
    /// Nobody takes anything any more.
    closed: bool,
}

#[derive(Debug, Default)]
struct Shared {
    waiting: Mutex<Waiting>,
    came: Condvar,
}

impl Shared {
    fn waiting(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where the threads put what happened.
#[derive(Debug, Clone)]
pub(super) struct Outbox(Arc<Shared>);

/// Where the loop takes it from.
#[derive(Debug)]
pub(super) struct Inbox(Arc<Shared>);

/// Both ends of a new one.
pub(super) fn channel() -> (Outbox, Inbox) {
    let shared = Arc::<Shared>::default();
    (Outbox(Arc::clone(&shared)), Inbox(shared))
}

/// Lets the oldest of `lines` go when there are twice as many as a log keeps, or they weigh twice what they may; how
/// many went. Not at every line more: each time costs as much as what is left.
fn let_go(lines: &mut Vec<String>, weight: &mut usize) -> usize {
    if lines.len() <= 2 * KEPT && *weight <= 2 * WEIGHT {
        return 0;
    }
    let mut gone = 0;
    for line in lines.iter() {
        if lines.len() - gone <= KEPT && *weight <= WEIGHT {
            break;
        }
        *weight -= line.len();
        gone += 1;
    }
    lines.drain(..gone);
    gone
}

impl Waiting {
    /// Lines of the log of `id`: behind those of it that wait already, unless something else came between.
    fn lines(&mut self, id: String, mut lines: Vec<String>, mut skipped: usize) {
        let mut weight = lines.iter().map(String::len).sum::<usize>();
        let mut before = None;
        for msg in self.rest.iter_mut().rev() {
            match msg {
                Msg::LogLines { id: of, .. } if *of == id => {
                    before = Some(msg);
                    break;
                }
                Msg::LogLines { .. } => {}
                _ => break,
            }
        }
        let known = self.weights.iter().position(|(of, _)| *of == id);
        let known = known.unwrap_or_else(|| {
            self.weights.push((id.clone(), 0));
            self.weights.len() - 1
        });
        let Some((_, held)) = self.weights.get_mut(known) else {
            return;
        };
        if let Some(Msg::LogLines {
            lines: there,
            skipped: went,
            ..
        }) = before
        {
            *held += weight;
            there.append(&mut lines);
            *went += skipped + let_go(there, held);
            return;
        }
        skipped += let_go(&mut lines, &mut weight);
        *held = weight;
        self.rest.push_back(Msg::LogLines { id, lines, skipped });
    }

    fn take(&mut self) -> Vec<Msg> {
        self.others = 0;
        self.weights.clear();
        self.keys.drain(..).chain(self.rest.drain(..)).collect()
    }
}

impl Outbox {
    /// Puts `msg` where the loop finds it, without waiting. `Err`: the loop is over.
    pub(super) fn send(&self, msg: Msg) -> Result<(), ()> {
        let mut waiting = self.0.waiting();
        if waiting.closed {
            return Err(());
        }
        match msg {
            Msg::Key(_) | Msg::Pasted(_) => waiting.keys.push_back(msg),
            Msg::LogLines { id, lines, skipped } => waiting.lines(id, lines, skipped),
            other => {
                waiting.others += 1;
                waiting.rest.push_back(other);
            }
        }
        self.0.came.notify_one();
        Ok(())
    }
}

impl Inbox {
    /// All that waits, what was typed first; waits for something for at most `wait`, and gives nothing when nothing
    /// came. Lines of a log alone are given only once the frame drawn at `drawn` has stood for a moment.
    pub(super) fn wait(&self, wait: Duration, drawn: Instant) -> Vec<Msg> {
        let until = Instant::now() + wait;
        let mut waiting = self.0.waiting();
        loop {
            let now = Instant::now();
            let lines_from = drawn + PACE;
            let at_once = !waiting.keys.is_empty() || waiting.others > 0;
            if at_once || now >= until || (!waiting.rest.is_empty() && now >= lines_from) {
                return waiting.take();
            }
            let next = match waiting.rest.is_empty() {
                true => until,
                false => until.min(lines_from),
            };
            waiting = self
                .0
                .came
                .wait_timeout(waiting, next.saturating_duration_since(now))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// All that waits now.
    pub(super) fn now(&self) -> Vec<Msg> {
        self.0.waiting().take()
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        let mut waiting = self.0.waiting();
        waiting.closed = true;
        waiting.take();
    }
}

#[cfg(test)]
#[path = "inbox_tests.rs"]
mod tests;
