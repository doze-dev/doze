//! What a running instance's processes say is wrong with it (`InstanceView.checks`, module protocol minor 6), and the
//! one verdict every surface draws from it. Health is not a state: an instance with a `bad` condition still looks
//! awake ([`crate::look`]); it is said beside the state, in the note, on the map and in Needs you.

use crate::model::Instance;

/// How bad a condition is (`status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Unwell {
    /// `warn`, or a level this build does not know: worth knowing, it still works.
    #[default]
    Warn,
    /// `bad`: something it should do, it cannot.
    Bad,
}

impl Unwell {
    /// Reads the daemon's word; one this build does not know is a warning.
    #[must_use]
    pub fn parse(word: &str) -> Self {
        if word == "bad" { Self::Bad } else { Self::Warn }
    }

    /// `warn` or `bad`.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Warn => "warn",
            Self::Bad => "bad",
        }
    }
}

/// One condition (`CheckView`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Check {
    /// `id`: stable within its module.
    pub id: String,
    /// `name`: one line, what is wrong.
    pub title: String,
    /// `status`.
    pub level: Unwell,
    /// `detail`: plain words, which may say what to do.
    pub detail: String,
    /// `fix`: the module action that mends it; empty for none.
    pub fix: String,
    /// `restart`: restarting it mends it.
    pub restart: bool,
    /// `doc`: a docs page about it.
    pub doc: String,
}

/// The condition of one that is in its first start ([`Check::id`]): it is not put to sleep for being idle, and a stop cuts that.
pub const FIRST_START: &str = "first_start";

/// Whether `v` runs and is in its first start, as far as anybody can tell.
#[must_use]
pub fn in_first_start(v: &Instance) -> bool {
    v.checks.iter().any(|c| c.id == FIRST_START)
}

/// Its worst condition's level, while it runs; `None` when nothing is known to be wrong (or it is not running, which
/// a daemon never reports conditions for).
#[must_use]
pub fn unwell(v: &Instance) -> Option<Unwell> {
    worst(v).map(|c| c.level)
}

/// Its worst condition (the daemon sends them worst first; this does not rely on it), while it runs.
#[must_use]
pub fn worst(v: &Instance) -> Option<&Check> {
    if !v.state.awake() {
        return None;
    }
    v.checks
        .iter()
        .enumerate()
        .max_by_key(|(i, c)| (c.level, std::cmp::Reverse(*i)))
        .map(|(_, c)| c)
}

/// Its conditions beside the worst, which the note only counts, while it runs.
pub fn besides(v: &Instance) -> impl Iterator<Item = &Check> {
    let first = worst(v);
    let runs = first.is_some();
    v.checks
        .iter()
        .filter(move |c| runs && !first.is_some_and(|w| std::ptr::eq(*c, w)))
}

/// The note's words for its conditions: the worst one's title, and how many more ("2 partitions are offline (and 1
/// more)").
#[must_use]
pub(crate) fn said(v: &Instance) -> Option<(String, Unwell)> {
    let c = worst(v)?;
    let more = v.checks.len().saturating_sub(1);
    let text = if more == 0 {
        c.title.clone()
    } else {
        format!("{} (and {more} more)", c.title)
    };
    Some((text, c.level))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::State;

    fn check(id: &str, level: Unwell) -> Check {
        Check {
            id: id.into(),
            title: format!("{id} is wrong"),
            level,
            ..Check::default()
        }
    }

    /// Every state, with and without conditions: only a running instance is unwell, and with the worst level.
    #[test]
    fn only_a_running_instance_is_unwell_and_with_its_worst() {
        let states = [
            ("reaped", false),
            ("booting", true),
            ("active", true),
            ("idle", true),
            ("crashing", false),
            ("failed", false),
            ("done", false),
        ];
        for (word, runs) in states {
            let mut v = Instance {
                state: State::parse(word),
                ..Instance::default()
            };
            assert_eq!(unwell(&v), None, "{word}: nothing reported");
            v.checks = vec![check("a", Unwell::Warn), check("b", Unwell::Bad)];
            let want = runs.then_some(Unwell::Bad);
            assert_eq!(unwell(&v), want, "{word}");
            assert_eq!(
                said(&v).map(|(t, _)| t),
                runs.then(|| "b is wrong (and 1 more)".to_owned()),
                "{word}"
            );
        }
        assert_eq!(Unwell::parse("bad"), Unwell::Bad);
        assert_eq!(Unwell::parse("notice"), Unwell::Warn, "a later word warns");
    }

    #[test]
    fn the_note_says_the_worst_drawn_as_a_problem_only_when_bad() {
        let now = std::time::SystemTime::now();
        let idle = std::time::Duration::from_secs(120);
        let mut v = Instance {
            state: State::Active,
            keep_awake: true,
            checks: vec![check("data_large", Unwell::Warn)],
            ..Instance::default()
        };
        let said = crate::note(&v, idle, now);
        assert_eq!(
            (said.text.as_str(), said.bad),
            ("data_large is wrong", false)
        );
        v.checks.push(check("offline", Unwell::Bad));
        let said = crate::note(&v, idle, now);
        assert_eq!(
            (said.text.as_str(), said.bad),
            ("offline is wrong (and 1 more)", true)
        );
        v.tainted = true;
        assert!(
            crate::note(&v, idle, now).text.starts_with("its last sync"),
            "a broken sync first"
        );
        v.tainted = false;
        v.checks.clear();
        assert_eq!(
            crate::note(&v, idle, now).text,
            "pinned",
            "nothing wrong: as before"
        );
    }
}
