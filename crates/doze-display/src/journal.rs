//! The journal's events as sentences: what happened to an instance, and why.

use std::borrow::Cow;
use std::time::{Duration, SystemTime};

use crate::gotime;
use crate::note::first_line;

/// What happened (`kind`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventKind {
    /// `wake`: a start began.
    Wake,
    /// `ready`: the start finished.
    Ready,
    /// `sleep`: stopped on purpose.
    Sleep,
    /// `crash`: exited by itself; the detail is how.
    Crash,
    /// `restart`: a crashed instance is being started again.
    Restart,
    /// `give_up`: the restart budget is spent.
    GiveUp,
    /// `failed`: a start did not complete; the detail is why.
    Failed,
    /// `step`: a setup or `on_ready` command ran; the detail names it.
    Step,
    /// `pin`: pinned awake (detail `on`) or unpinned.
    Pin,
    /// `health`: a running instance's process raised or cleared a condition; the detail is `bad: <title>`,
    /// `warn: <title>` or `cleared: <title>`.
    Health,
    /// A kind this crate does not know, said as it came.
    Other(String),
}

impl EventKind {
    /// Reads the journal's word.
    #[must_use]
    pub fn parse(word: &str) -> Self {
        match word {
            "wake" => Self::Wake,
            "ready" => Self::Ready,
            "sleep" => Self::Sleep,
            "crash" => Self::Crash,
            "restart" => Self::Restart,
            "give_up" => Self::GiveUp,
            "failed" => Self::Failed,
            "step" => Self::Step,
            "pin" => Self::Pin,
            "health" => Self::Health,
            other => Self::Other(other.to_owned()),
        }
    }
}

/// Why something happened (`cause`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Cause {
    /// No cause given, or one this crate does not know.
    #[default]
    Unknown,
    /// `connection`: a client connected.
    Connection,
    /// `dependency`: an instance that needs it started; it is named.
    Dependency(String),
    /// `command`: someone asked (the CLI, the app, the API).
    Command,
    /// `restart`: the restart policy.
    Restart,
    /// `idle`: nobody held it for the idle time.
    Idle,
    /// `shutdown`: the daemon is stopping.
    Shutdown,
    /// `watch`: a file it watches changed; the path is named.
    Watch(String),
}

impl Cause {
    /// Reads the journal's `kind` and `by`.
    #[must_use]
    pub fn parse(kind: &str, by: &str) -> Self {
        match kind {
            "connection" => Self::Connection,
            "dependency" => Self::Dependency(by.to_owned()),
            "command" => Self::Command,
            "restart" => Self::Restart,
            "idle" => Self::Idle,
            "shutdown" => Self::Shutdown,
            "watch" => Self::Watch(by.to_owned()),
            _ => Self::Unknown,
        }
    }

    /// With the path of a watched file as it is from the project's folder `dir`, when it is in there.
    #[must_use]
    pub fn from_folder(self, dir: &std::path::Path) -> Self {
        match self {
            Self::Watch(path) => match std::path::Path::new(&path).strip_prefix(dir) {
                // The folder itself has no name beside it.
                Ok(near) if near.as_os_str().is_empty() => Self::Watch(path),
                Ok(near) => Self::Watch(near.display().to_string()),
                Err(_) => Self::Watch(path),
            },
            other => other,
        }
    }
}

/// One line of the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// `time`.
    pub time: SystemTime,
    /// `kind`.
    pub kind: EventKind,
    /// `instance`: whose event it is.
    pub instance: String,
    /// `cause`.
    pub cause: Cause,
    /// `took`: for a ready, the time since its wake.
    pub took: Duration,
    /// `detail`.
    pub detail: String,
}

/// An event as a sentence: "woke (api needed it)", "ready in 1.2s". (Go: `Event`.)
#[must_use]
pub fn sentence(e: &Event) -> String {
    let because: Cow<'_, str> = match &e.cause {
        Cause::Connection => " (a connection)".into(),
        Cause::Dependency(by) => format!(" ({by} needed it)").into(),
        Cause::Command => " (asked for)".into(),
        Cause::Restart => " (restart policy)".into(),
        Cause::Idle => " (idle)".into(),
        Cause::Shutdown => " (shutting down)".into(),
        Cause::Watch(path) => format!(" ({path} changed)").into(),
        Cause::Unknown => "".into(),
    };
    let took = if e.took.is_zero() {
        String::new()
    } else {
        format!(
            " in {}",
            gotime::duration_string(gotime::round(gotime::nanos(e.took), gotime::MILLISECOND))
        )
    };
    let detail = &e.detail;
    match &e.kind {
        // the detail is often the cause again ("asked for"): say it once
        EventKind::Wake if !detail.is_empty() && !because.contains(detail.as_str()) => {
            format!("woke{because} — {detail}")
        }
        EventKind::Wake => format!("woke{because}"),
        EventKind::Ready => format!("ready{took}"),
        // Only a restart stops something for a file.
        EventKind::Sleep if matches!(e.cause, Cause::Watch(_)) => {
            format!("restarted: {}", cause_words(&e.cause))
        }
        EventKind::Sleep => format!("went to sleep{because}"),
        EventKind::Crash => format!("crashed: {detail}"),
        EventKind::Restart => format!("restarting{because}"),
        EventKind::GiveUp => format!("gave up restarting: {detail}"),
        EventKind::Failed => format!("failed{took}: {}", first_line(detail)),
        EventKind::Step => format!("step {detail}{took}"),
        EventKind::Pin if detail == "on" => "pinned awake".to_owned(),
        EventKind::Pin => "unpinned".to_owned(),
        // What was raised is said as its title; what was cleared says so.
        EventKind::Health => match detail.split_once(": ") {
            Some(("cleared", title)) => format!("no longer: {title}"),
            Some(("bad" | "warn", title)) => title.to_owned(),
            _ => detail.clone(),
        },
        EventKind::Other(kind) => match kind.as_str() {
            "share.new" => "started empty: its data is new".to_owned(),
            "share.late" => format!("went on without {detail}: not stopped in time"),
            _ => kind.clone(),
        },
    }
}

/// What made a run happen, in a few words: "api needs it", "you asked". (Go: `CauseWords`.)
#[must_use]
pub fn cause_words(c: &Cause) -> Cow<'_, str> {
    match c {
        Cause::Dependency(by) => format!("{by} needs it").into(),
        Cause::Command => "you asked".into(),
        Cause::Watch(path) => format!("{path} changed").into(),
        Cause::Connection => "a connection".into(),
        Cause::Restart => "restart policy".into(),
        Cause::Unknown | Cause::Idle | Cause::Shutdown => "doze up".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_for_a_saved_file_is_a_restart() {
        let e = |path: &str| Event {
            time: SystemTime::UNIX_EPOCH,
            kind: EventKind::Sleep,
            instance: "web".into(),
            cause: Cause::Watch(path.into()).from_folder(std::path::Path::new("/p/shop")),
            took: Duration::ZERO,
            detail: String::new(),
        };
        assert_eq!(
            sentence(&e("/p/shop/server.ts")),
            "restarted: server.ts changed"
        );
        let beside = sentence(&e("/p/shop-lib/a.ts"));
        assert_eq!(beside, "restarted: /p/shop-lib/a.ts changed");
    }

    #[test]
    fn a_health_event_says_its_title_or_that_it_cleared() {
        let e = |detail: &str| Event {
            time: SystemTime::UNIX_EPOCH,
            kind: EventKind::parse("health"),
            instance: "events".into(),
            cause: Cause::Unknown,
            took: Duration::ZERO,
            detail: detail.into(),
        };
        assert_eq!(
            sentence(&e("bad: 2 partitions are offline")),
            "2 partitions are offline"
        );
        assert_eq!(sentence(&e("warn: data passed 20 GB")), "data passed 20 GB");
        assert_eq!(
            sentence(&e("cleared: data passed 20 GB")),
            "no longer: data passed 20 GB"
        );
        assert_eq!(sentence(&e("odd")), "odd");
    }
}
