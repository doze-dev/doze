//! Why a container stopped, for the app: which containers' last lines to read (each once per stop, from the log the
//! engine keeps, which wakes nothing), the short cause on their rows, and the panel on their page. The words are
//! `doze_containers_view::why`'s; this only gathers its facts from the folded state.

use super::logs::LogRead;
use super::state::EngineState;
use super::tab::ListPage;
use doze_containers_view::Container;
use doze_containers_view::why::{self as words, Facts, Why};
use doze_containers_view::{Invocation, Os};
use std::collections::BTreeMap;

/// How many of its last lines are read.
pub const TAIL: u64 = words::TAIL;

/// The last lines read of each container that stopped, by name: the stop they were read for ([`key`]), and what was
/// read, nothing until it was. Kept by the app between reads; a container that stopped again is read again.
pub type Tails = BTreeMap<String, (String, Option<LogRead>)>;

/// Which stop of `c` its lines are of: a container that restarts and fails again has another.
#[must_use]
pub fn key(c: &Container) -> String {
    format!(
        "{}:{}:{:?}:{:?}",
        c.id,
        c.started_ms.unwrap_or(0),
        c.exit_code,
        c.phase
    )
}

/// The containers whose lines are wanted: each that failed ([`words::failed`]) and was not read for this stop.
#[must_use]
pub fn wanted(e: &EngineState, tails: &Tails) -> Vec<(String, String)> {
    e.containers
        .iter()
        .filter(|c| words::failed(c, &e.notices))
        .map(|c| (c.name.clone(), key(c)))
        .filter(|(name, key)| tails.get(name).is_none_or(|(k, _)| k != key))
        .collect()
}

/// Why `c` stopped, from `lines` (its last log lines; empty when none were read).
#[must_use]
pub fn of(e: &EngineState, c: &Container, lines: &[String]) -> Option<Why> {
    words::why(
        c,
        &Facts {
            lines,
            notices: &e.notices,
            images: &e.images,
            arch: super::tab::host_arch(),
            os: Os::here(),
            inv: Invocation::DOZE,
        },
    )
}

/// Why the container `name` stopped, from the lines read of it (`tails`) or else `page_log` (its page's log).
#[must_use]
pub fn page(e: &EngineState, name: &str, tails: &Tails, page_log: Option<&LogRead>) -> Option<Why> {
    let c = e.containers.iter().find(|c| c.name == name)?;
    let read = tails.get(name).and_then(|(_, l)| l.as_ref()).or(page_log);
    let mut w = of(e, c, read.map_or(&[], |l| &l.lines))?;
    match read {
        None => return Some(words::before_the_log(w)),
        Some(l) if l.unread.is_some() && l.lines.is_empty() && w.cause == words::Cause::Unknown => {
            w.from = NOT_READ;
        }
        Some(_) => {}
    }
    Some(w)
}

/// Said in place of "it wrote nothing" when nobody knows.
const NOT_READ: &str = "its log could not be read";

/// Each row of a container that failed says its cause in a few words in place of `exit code 1`, once its lines are
/// read (or the engine says it); a cause with no short words leaves the row as it was.
pub fn mark(list: &mut ListPage, e: &EngineState, tails: &Tails) {
    for row in list.groups.iter_mut().flat_map(|g| g.rows.iter_mut()) {
        let Some(c) = e.containers.iter().find(|c| c.name == row.name) else {
            continue;
        };
        let lines = tails
            .get(&c.name)
            .and_then(|(_, l)| Some(l.as_ref()?.lines.as_slice()))
            .unwrap_or_default();
        if let Some(short) = of(e, c, lines).and_then(|w| w.short) {
            row.because = short;
            row.because_tone = "bad";
            row.trouble = true;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::containers::fixtures;

    #[test]
    fn a_failed_container_is_read_once_per_stop_and_its_row_says_why() {
        let e = fixtures::named("why").unwrap();
        let mut tails = Tails::new();
        let want = wanted(&e, &tails);
        let mut names: Vec<&str> = want.iter().map(|(n, _)| n.as_str()).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            ["blog-worker-1", "pg", "search"],
            "the awake and the asleep are not read"
        );
        for (name, key) in want {
            let lines = fixtures::log(&name);
            tails.insert(
                name,
                (
                    key,
                    Some(LogRead {
                        lines,
                        unread: None,
                    }),
                ),
            );
        }
        assert!(wanted(&e, &tails).is_empty(), "read once per stop");
        let mut again = e.clone();
        if let Some(c) = again.containers.iter_mut().find(|c| c.name == "pg") {
            c.started_ms = c.started_ms.map(|s| s + 1);
        }
        assert_eq!(wanted(&again, &tails).len(), 1, "stopped again: read again");
        let mut list = crate::containers::containers(&e, true, fixtures::NOW);
        mark(&mut list, &e, &tails);
        let because = |name: &str| {
            list.groups
                .iter()
                .flat_map(|g| g.rows.iter())
                .find(|r| r.name == name)
                .map(|r| (r.because.clone(), r.because_tone))
                .unwrap()
        };
        assert_eq!(because("pg"), ("needs POSTGRES_PASSWORD".into(), "bad"));
        assert_eq!(
            because("blog-worker-1"),
            ("needs DATABASE_URL".into(), "bad")
        );
        assert_eq!(because("search"), ("port 7700 is taken".into(), "bad"));
        let w = page(&e, "pg", &tails, None).unwrap();
        assert_eq!(w.title, "Postgres needs a password to start");
        assert!(page(&e, "blog-web-1", &tails, None).is_none());
    }

    /// Only a log that was read to its end is said to have nothing in it.
    #[test]
    fn a_log_that_was_not_read_is_not_an_empty_one() {
        let mut e = fixtures::named("why").unwrap();
        e.notices.clear();
        let from = |read: Option<&LogRead>| page(&e, "pg", &Tails::new(), read).unwrap().from;
        assert_eq!(from(None), words::READING);
        let read = LogRead::default();
        assert_eq!(from(Some(&read)), "it wrote nothing to its log");
        assert_eq!(read.nothing(), "Nothing written yet.");
        let read = LogRead::of(Err("the engine sent no more".into()));
        assert_eq!(from(Some(&read)), NOT_READ);
        assert_eq!(read.nothing(), "the engine sent no more");
    }
}
