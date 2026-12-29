//! How long each service took to become ready while a verb runs, from the daemon's journal (Go `watchReady`): the
//! verb's answer does not say, its `ready` event does. Best effort: a daemon that cannot be subscribed to yields no
//! durations, and a line without one is still right. What was found wrong with it before it was ready is in the same journal.

use crate::stack::Stack;
use doze_control::types::journal::{Event, kind};
use doze_control::{Connection, Stream, StreamEvent, Subscription, Topic};
use doze_journal::HEALTH;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long to wait for a ready event after a verb answered: they travel separately.
const GRACE: Duration = Duration::from_millis(150);
/// A verb that answered faster than this started nothing, so there is no event to wait for.
const INSTANT: Duration = Duration::from_millis(5);

/// The journal, followed from now on, on its own connection: the reader of a connection hands each stream its frames
/// in turn, so a journal nobody drains while a long verb runs must not share the verb's connection.
pub(crate) struct Ready {
    _conn: Option<Connection>,
    stream: Option<Stream>,
    took: HashMap<String, Duration>,
    /// What is wrong with each now, as the journal says it: `warn: …`, `bad: …`.
    wrong: HashMap<String, Vec<String>>,
}

impl Ready {
    pub(crate) fn watch(stack: &Stack) -> Ready {
        let sub = Subscription::to(&[Topic::Journal]);
        let conn = stack.read().ok().flatten();
        Ready {
            stream: conn.as_ref().and_then(|c| c.subscribe(&sub).ok()),
            _conn: conn,
            took: HashMap::new(),
            wrong: HashMap::new(),
        }
    }

    /// How long `name` took to become ready, or zero when the journal did not say. `verb_took` is how long the
    /// verb itself took to answer.
    pub(crate) fn of(&mut self, name: &str, verb_took: Duration) -> Duration {
        let wait = if verb_took < INSTANT {
            Duration::ZERO
        } else {
            GRACE
        };
        let deadline = Instant::now() + wait;
        loop {
            if let Some(d) = self.took.remove(name) {
                return d;
            }
            let Some(stream) = &self.stream else {
                return Duration::ZERO;
            };
            let left = deadline.saturating_duration_since(Instant::now());
            match stream.next_timeout(left.max(Duration::from_millis(1))) {
                Some(StreamEvent::Frame(f)) => {
                    if let Some(e) = f.event {
                        self.heard(e);
                    }
                }
                Some(StreamEvent::End(_) | StreamEvent::Lost(_)) => self.stream = None,
                None if Instant::now() >= deadline => return Duration::ZERO,
                None => {}
            }
        }
    }

    fn heard(&mut self, e: Event) {
        match e.kind.as_str() {
            kind::READY => {
                self.took.insert(e.instance, e.took.to_std());
            }
            HEALTH => {
                let (what, title) = e.detail.split_once(": ").unwrap_or_default();
                let its = self.wrong.entry(e.instance).or_default();
                its.retain(|t| t != title);
                if what != "cleared" && !title.is_empty() {
                    its.push(title.to_owned());
                }
            }
            _ => {}
        }
    }

    /// What was wrong with `name` when it was ready, a line each; asked after [`Ready::of`].
    pub(crate) fn wrong(&mut self, name: &str) -> Vec<String> {
        self.wrong.remove(name).unwrap_or_default()
    }

    pub(crate) fn stop(self) {
        if let Some(s) = self.stream {
            s.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_wrong_when_it_is_ready_is_kept_for_its_line() {
        let mut r = Ready {
            _conn: None,
            stream: None,
            took: HashMap::new(),
            wrong: HashMap::new(),
        };
        let mut hear = |kind: &str, instance: &str, detail: &str| {
            r.heard(Event {
                kind: kind.into(),
                instance: instance.into(),
                detail: detail.into(),
                ..Event::default()
            });
        };
        hear("wake", "api", "warn: of a wake");
        hear(
            "health",
            "api",
            "warn: port 24310 is answered by my-tunnel (pid 8), not by api",
        );
        hear("health", "api", "bad: no disk: /data");
        hear("health", "db", "bad: of another");
        hear("health", "api", "cleared: no disk: /data");
        assert_eq!(
            r.wrong("api"),
            ["port 24310 is answered by my-tunnel (pid 8), not by api"]
        );
        assert!(r.wrong("api").is_empty(), "said once");
    }
}
