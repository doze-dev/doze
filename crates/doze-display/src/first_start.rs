//! The first start of a container on new data, as a surface says it. Its daemon says that it is not known to be finished
//! ([`FirstStart`]); while it is at work the container is on its way ([`crate::Look::Waking`]), whatever its check says.

use crate::look::{Look, look};
use crate::model::{Instance, Snapshot, State};

/// What its daemon says of a first start that a stop now cuts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FirstStart {
    /// None is cut, or the daemon does not say.
    #[default]
    None,
    /// It is awake, and was not seen to finish.
    Unfinished,
    /// Nothing says yet that others can use it.
    AtWork,
}

impl FirstStart {
    /// The wire's word (`InstanceView::first_start`). One this build does not know is a first start all the same.
    #[must_use]
    pub fn parse(word: &str) -> FirstStart {
        match word {
            "" => FirstStart::None,
            "at_work" => FirstStart::AtWork,
            _ => FirstStart::Unfinished,
        }
    }
}

/// What it is at, for a row.
pub const SETS_UP: &str = "setting itself up for the first time";

/// What is said of one that does not run, and whose first start was cut off.
const CUT_OFF: &str =
    "no connection wakes it: its first start was cut off, and `doze up` says what can be done";

/// The condition of one whose port nothing listens on yet ([`crate::Check::id`]).
pub const FIRST_START: &str = "first_start";

/// Whether a stop of `v` now cuts its first start: the next one asks what becomes of its data.
#[must_use]
pub fn in_first_start(v: &Instance) -> bool {
    v.first_start != FirstStart::None
}

/// Whether no idle rule puts it to sleep, for its first start may be at work.
#[must_use]
pub fn is_left_awake(v: &Instance) -> bool {
    in_first_start(v) || v.checks.iter().any(|c| c.id == FIRST_START)
}

/// Whether it runs and is at work on its first start.
#[must_use]
pub fn sets_up(v: &Instance) -> bool {
    v.first_start == FirstStart::AtWork && v.state.awake()
}

/// What it is at, and what is missing yet; `None` for any other.
pub(crate) fn said(v: &Instance) -> Option<String> {
    if look(v) != Look::Waking || !sets_up(v) {
        return None;
    }
    let missing = v.checks.first().map(|c| c.title.as_str());
    Some(match missing {
        Some(why) => format!("{SETS_UP} · {why}"),
        None => SETS_UP.to_owned(),
    })
}

/// Why no connection wakes one whose first start was cut off, and what to do; `None` for any other.
pub(crate) fn cut_off(v: &Instance) -> Option<&'static str> {
    let asleep = look(v) == Look::Asleep && v.first_start_cut;
    asleep.then_some(CUT_OFF)
}

/// What `v`, which starts, waits for: something it needs that is at work on its first start.
pub(crate) fn waited_for<'a>(v: &Instance, snap: &'a Snapshot) -> Option<&'a str> {
    if v.state != State::Booting {
        return None;
    }
    let all = snap.instances.iter();
    all.filter(|o| v.needs.contains(&o.name) && sets_up(o))
        .map(|o| o.name.as_str())
        .next()
}

#[cfg(test)]
#[path = "first_start_tests.rs"]
mod tests;
