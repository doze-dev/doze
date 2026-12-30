//! Telling a daemon that hangs from one with nothing to say. A daemon speaks when something happens, so silence on a
//! connection that is open proves nothing. While the window shows, one that has been silent for a while is asked, and its answer
//! counts for a minute: one that stops answering later is found by the next question. One that does not answer is asked ever
//! less often. The hub's look every two seconds finds who is due, so a silent daemon costs no timer, and one short question a
//! minute; one that speaks, or whose window is hidden, costs nothing.

use std::sync::Arc;
use std::time::{Duration, Instant};

use doze_control::Request;
use doze_projects::StackKey;

use super::Hub;
#[cfg(unix)]
use super::Shared;
use crate::apart::{self, lock};
use crate::changed::{Changed, Parts};
use crate::conn::Conn;

/// How long it may take to answer: it takes milliseconds, but a short pause is no fault.
const ANSWERS_WITHIN: Duration = Duration::from_secs(10);
/// How long an answer counts, in times the silence after which one is asked ([`crate::Options::ask_after`]): a minute.
const ANSWER_COUNTS: u32 = 6;
/// The wait before one that did not answer is asked again, doubled up to [`AGAIN_MAX`].
const AGAIN: Duration = Duration::from_secs(10);
const AGAIN_MAX: Duration = Duration::from_secs(60);

/// What a daemon is asked: something it answers from memory. `status` samples the containers' engine, so with an engine that
/// hangs every stack that has a container would be said not to answer. No word is held by nobody, and an older daemon does
/// not know the question: either says so at once.
fn a_question() -> Request {
    Request::holding("")
}

/// One connection's silence.
#[derive(Debug, Default)]
pub(super) struct Quiet {
    /// The mark of the last word heard: another one is another word.
    word: u64,
    /// Since when that is the last word.
    since: Option<Instant>,
    /// When it was asked last in this silence.
    asked: Option<Instant>,
    asking: bool,
    /// It did not answer: when it is asked next, and the wait that led there.
    hangs: Option<(Instant, Duration)>,
}

impl Quiet {
    /// Hears the last `word`. Whether it is to be asked now: `after` so long a silence.
    fn due(&mut self, word: u64, now: Instant, after: Duration) -> bool {
        if self.since.is_none() || word != self.word {
            (self.word, self.since) = (word, Some(now));
            (self.asked, self.hangs) = (None, None);
        }
        let gone = |t: Option<Instant>| t.map(|t| now.saturating_duration_since(t));
        let silent = gone(self.since).is_some_and(|s| s >= after);
        let asked = gone(self.asked).is_some_and(|s| s < after * ANSWER_COUNTS);
        !self.asking
            && match self.hangs {
                Some((next, _)) => now >= next,
                None => silent && !asked,
            }
    }

    fn begin(&mut self, now: Instant) {
        (self.asked, self.asking) = (Some(now), true);
    }

    /// There was no thread to ask it on: it is due still.
    fn not_asked(&mut self) {
        (self.asked, self.asking) = (None, false);
    }

    /// The question is over. The wait before the next one, when it did not answer.
    fn end(&mut self, answered: bool, now: Instant) -> Option<Duration> {
        self.asking = false;
        self.hangs = (!answered).then(|| {
            let wait = self.hangs.map_or(AGAIN, |(_, w)| (w * 2).min(AGAIN_MAX));
            (now + wait, wait)
        });
        self.hangs.map(|(_, wait)| wait)
    }

    /// The window shows again: whoever is silent is asked once more.
    pub(super) fn shown(&mut self) {
        self.asked = None;
        if let Some((next, _)) = &mut self.hangs {
            *next = Instant::now();
        }
    }
}

/// `t` as the mark of a word.
fn mark(t: Option<std::time::SystemTime>) -> u64 {
    t.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
}

impl Hub {
    /// Asks each daemon whose silence is due, each on a thread of its own: one that hangs holds up only its own answer.
    #[allow(clippy::disallowed_methods, reason = "it waits on its own thread")]
    pub(super) fn ask_the_quiet(&self) {
        let now = Instant::now();
        let mut inner = lock(&self.shared.inner);
        let inner = &mut *inner;
        let (stacks, quiet) = (&inner.stacks, &mut inner.quiet);
        quiet.retain(|k, _| stacks.contains_key(k));
        for (key, s) in stacks {
            let (conn, last) = s.with_state(|st| (st.view.link.conn, st.view.link.last_frame));
            let q = quiet.entry(key.clone()).or_default();
            let due = q.due(mark(last), now, self.shared.o.ask_after);
            // A connection that is down for a reason of its own is dialled again by who follows it.
            let open = conn == Conn::Live || q.hangs.is_some();
            if inner.hidden || inner.acting.contains(key) || !(due && open) {
                continue;
            }
            q.begin(now);
            let client = (self.shared.o.dial)(key, &key.socket());
            let client = client.with_timeout(Some(ANSWERS_WITHIN));
            let (weak, key) = (Arc::downgrade(&self.shared), key.clone());
            let asks = move || {
                let answer = client.dial().and_then(|c| c.call(a_question()));
                // A refusal is an answer, and here the only one.
                let hangs = answer.is_err_and(|e| {
                    e.is_unreachable() || matches!(e, doze_control::Error::Timeout(_))
                });
                if let Some(shared) = weak.upgrade() {
                    Hub { shared }.asked(&key, last, !hangs);
                }
            };
            if !apart::start("doze-desk asks", asks) {
                q.not_asked();
            }
        }
    }

    /// The daemon of `key`, whose last word was `last` when it was asked, answered or did not.
    fn asked(&self, key: &StackKey, last: Option<std::time::SystemTime>, answered: bool) {
        let mut inner = lock(&self.shared.inner);
        let Some(q) = inner.quiet.get_mut(key) else {
            return;
        };
        let hung = q.hangs.is_some();
        let again = q.end(answered, Instant::now());
        let Some(s) = inner.stacks.get(key) else {
            return;
        };
        let now = self.shared.o.clock.now();
        let moved = s.with_state(|st| {
            let link = &mut st.view.link;
            match again {
                // It spoke meanwhile.
                Some(_) if link.last_frame != last => return false,
                Some(wait) => link.hangs(now, wait),
                None if hung => link.frame(now),
                None => return false,
            }
            true
        });
        drop(inner);
        if moved {
            self.changed(Changed::stack(key, Parts::CONN));
        }
    }
}

/// The containers engine's own silence, by the same rule.
#[cfg(unix)]
#[allow(clippy::disallowed_methods, reason = "it waits on its own thread")]
pub(super) fn ask_the_engine(shared: &Arc<Shared>) {
    use crate::containers::Reach;
    let super::EngineSource::Socket(socket) = &shared.o.engine else {
        return;
    };
    let word = {
        let e = lock(&shared.engine);
        if e.reach != Reach::Connected && e.hangs_since.is_none() {
            return;
        }
        e.heard_ms
    };
    let hidden = lock(&shared.inner).hidden;
    let mut q = lock(&shared.engine_quiet);
    if !q.due(word, Instant::now(), shared.o.ask_after) || hidden {
        return;
    }
    q.begin(Instant::now());
    drop(q);
    let (weak, socket) = (Arc::downgrade(shared), socket.clone());
    let asks = move || {
        // It has five seconds each time: a shorter pause than both is no fault.
        let answered = super::engine::answers(&socket) || super::engine::answers(&socket);
        let Some(shared) = weak.upgrade() else { return };
        lock(&shared.engine_quiet).end(answered, Instant::now());
        let mut e = lock(&shared.engine);
        let moved = if answered {
            e.answers()
        } else {
            e.heard_ms == word && e.hangs()
        };
        drop(e);
        if moved {
            super::engine::tell(&shared);
        }
    };
    if !apart::start("doze-desk asks", asks) {
        lock(&shared.engine_quiet).not_asked();
    }
}

#[cfg(test)]
#[path = "quiet_tests.rs"]
mod tests;
