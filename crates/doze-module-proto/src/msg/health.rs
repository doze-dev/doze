//! What is wrong with a running instance, said by the process that knows (minor 6). A plan process with
//! [`Process::notify`](super::run::Process::notify) is started with a channel of its own (doze-os's, as a module
//! process gets: its stdin on Unix, a named pipe named in its environment on Windows), and writes a [`Report`] on it as
//! one frame of kind `Event` whenever its set changes: the whole set, never a change, so a lost or repeated frame
//! leaves nothing stale. An empty report is "nothing known to be wrong".
//!
//! Health is not a state. An instance with a `bad` condition is still awake: nothing restarts it, puts it to sleep or
//! keeps it awake for it. Its conditions go when its process does (a stop, a crash, a sleep). The host keeps at most
//! [`MAX_CONDITIONS`], each id [`id_ok`], its title and detail cut to [`MAX_TITLE`] and [`MAX_DETAIL`] characters.
//!
//! This supersedes [`Event::Health`](super::console::Event::Health), which nothing sends; it stays decodable until
//! the next major.

use doze_order::Order;
use minicbor::{Decode, Encode};

/// The most conditions the host keeps from one report.
pub const MAX_CONDITIONS: usize = 16;
/// The longest condition id.
pub const MAX_ID: usize = 48;
/// The longest title, in characters.
pub const MAX_TITLE: usize = 120;
/// The longest detail, in characters.
pub const MAX_DETAIL: usize = 400;

/// The whole current set of things wrong with one instance, as one process sees it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Encode, Decode)]
pub struct Report {
    #[n(0)]
    #[cbor(default)]
    pub conditions: Vec<Condition>,
}

/// One thing wrong.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct Condition {
    /// Stable, unique within the module, `[a-z0-9_.]` (`partition_offline`, `no_container_engine`).
    #[n(0)]
    pub id: String,
    /// `None`: a level this build does not know (one added later), shown as a warning.
    #[n(1)]
    pub level: Option<Level>,
    /// One line: "2 partitions are offline".
    #[n(2)]
    pub title: String,
    /// Plain words, which may say what to do.
    #[n(3)]
    #[cbor(default)]
    pub detail: String,
    /// What mends it, when something does.
    #[n(4)]
    pub fix: Option<Fix>,
    /// A docs page about it.
    #[n(5)]
    pub doc: Option<String>,
}

/// How bad. The words are the console checks' (`blocks::check`): there is no `ok`, an empty report is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode)]
pub enum Level {
    /// Worth knowing; it still works.
    #[n(0)]
    Warn,
    /// Something it should do, it cannot.
    #[n(1)]
    Bad,
}

impl Level {
    /// `warn` or `bad`.
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Warn => "warn",
            Level::Bad => "bad",
        }
    }
}

/// What mends a condition.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum Fix {
    /// One of the module's actions (an id from `Manifest.actions`).
    #[n(0)]
    Action(#[n(0)] String),
    /// Restarting the instance. Offered, never done by itself.
    #[n(1)]
    Restart,
}

impl Condition {
    /// A condition of `level`, with nothing but its id and title.
    pub fn new(level: Level, id: impl Into<String>, title: impl Into<String>) -> Condition {
        Condition {
            id: id.into(),
            level: Some(level),
            title: title.into(),
            detail: String::new(),
            fix: None,
            doc: None,
        }
    }

    /// A `warn` condition.
    pub fn warn(id: impl Into<String>, title: impl Into<String>) -> Condition {
        Condition::new(Level::Warn, id, title)
    }

    /// A `bad` condition.
    pub fn bad(id: impl Into<String>, title: impl Into<String>) -> Condition {
        Condition::new(Level::Bad, id, title)
    }

    /// With its detail.
    #[must_use]
    pub fn detail(mut self, detail: impl Into<String>) -> Condition {
        self.detail = detail.into();
        self
    }

    /// With what mends it.
    #[must_use]
    pub fn fix(mut self, fix: Fix) -> Condition {
        self.fix = Some(fix);
        self
    }

    /// With a docs page.
    #[must_use]
    pub fn doc(mut self, url: impl Into<String>) -> Condition {
        self.doc = Some(url.into());
        self
    }

    /// Its level, a level this build does not know read as [`Level::Warn`].
    pub fn severity(&self) -> Level {
        self.level.unwrap_or(Level::Warn)
    }
}

/// Whether `id` is one the host keeps: 1 to [`MAX_ID`] of `[a-z0-9_.]`.
pub fn id_ok(id: &str) -> bool {
    (1..=MAX_ID).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
}

/// What was cut from a report to keep it within the limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cut {
    /// Conditions past [`MAX_CONDITIONS`], or with an id that is not [`id_ok`] or repeated.
    pub dropped: usize,
    /// Titles or details shortened.
    pub shortened: usize,
}

impl Cut {
    /// Nothing was cut.
    pub fn none(self) -> bool {
        self == Cut::default()
    }
}

/// `report` within the limits: a bad or repeated id dropped, the first [`MAX_CONDITIONS`] kept, each title and detail
/// shortened to its limit; then worst first, by id.
pub fn limit(report: Report) -> (Vec<Condition>, Cut) {
    let mut cut = Cut::default();
    let mut kept: Vec<Condition> = Vec::new();
    for mut c in report.conditions {
        if kept.len() == MAX_CONDITIONS || !id_ok(&c.id) || kept.iter().any(|k| k.id == c.id) {
            cut.dropped += 1;
            continue;
        }
        if shorten(&mut c.title, MAX_TITLE) | shorten(&mut c.detail, MAX_DETAIL) {
            cut.shortened += 1;
        }
        kept.push(c);
    }
    sort(&mut kept);
    (kept, cut)
}

/// Worst first, then by id: the order every surface lists them in.
pub fn sort(conditions: &mut [Condition]) {
    conditions.order_by(|a, b| {
        b.severity()
            .cmp(&a.severity())
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn shorten(s: &mut String, max: usize) -> bool {
    match s.char_indices().nth(max) {
        Some((at, _)) => {
            s.truncate(at);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn a_report_is_kept_within_the_limits_worst_first() {
        let mut conditions = vec![
            Condition::warn("data_large", "data passed 20 GB"),
            Condition::bad("Bad-Id", "dropped"),
            Condition::bad("partition_offline", "é".repeat(MAX_TITLE + 5))
                .detail("x".repeat(MAX_DETAIL + 1)),
            Condition::warn("data_large", "a repeat is dropped"),
        ];
        for i in 0..20 {
            conditions.push(Condition::warn(format!("c{i:02}"), "filler"));
        }
        let (kept, cut) = limit(Report { conditions });
        assert_eq!(kept.len(), MAX_CONDITIONS);
        assert_eq!(kept[0].id, "partition_offline", "bad first");
        assert_eq!(kept[0].title.chars().count(), MAX_TITLE);
        assert_eq!(kept[0].detail.len(), MAX_DETAIL);
        assert_eq!(kept[1].id, "c00", "then by id");
        assert_eq!(
            cut,
            Cut {
                dropped: 2 + 6,
                shortened: 1
            }
        );
        assert!(limit(Report::default()).1.none());
    }

    #[test]
    fn ids_are_short_lowercase_words() {
        for ok in ["a", "partition_offline", "saves.sqs", &"x".repeat(MAX_ID)] {
            assert!(id_ok(ok), "{ok}");
        }
        for bad in [
            "",
            "Upper",
            "with space",
            "dash-ed",
            &"x".repeat(MAX_ID + 1),
        ] {
            assert!(!id_ok(bad), "{bad}");
        }
    }
}
