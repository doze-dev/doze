//! A container's Logs tab: find, a level filter and copy. A container's log carries no level of its own, so the level
//! is guessed from the words in each line, and the tab says so. Lines come with the time the engine stamped on each
//! (doze-containers-view's `logs::stamped` takes it apart); find, the level and Copy look only at what the container
//! wrote.

use doze_containers_view::logs::stamped;

/// What was read of a container's log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogRead {
    pub lines: Vec<String>,
    /// Why these are not all of them, or none: a log that could not be read is not one with nothing in it.
    pub unread: Option<String>,
}

impl LogRead {
    /// The log that was asked for, with why it was not read in place of its lines.
    #[must_use]
    pub fn of(asked: Result<LogRead, String>) -> LogRead {
        asked.unwrap_or_else(|why| LogRead {
            unread: Some(why),
            ..LogRead::default()
        })
    }

    /// What stands in place of the lines when there are none.
    #[must_use]
    pub fn nothing(&self) -> &str {
        self.unread.as_deref().unwrap_or("Nothing written yet.")
    }
}

/// What the container wrote of a kept line, without the engine's stamp.
#[must_use]
pub fn text(line: &str) -> &str {
    stamped(line, None).1
}

/// Which lines the level filter keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Level {
    /// Every line.
    #[default]
    All,
    /// Lines that read as warnings or errors.
    Warnings,
    /// Lines that read as errors.
    Errors,
}

impl Level {
    /// The three, in the filter's order.
    pub const ALL: [Level; 3] = [Level::All, Level::Warnings, Level::Errors];

    /// Its word on the filter.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Level::All => "All",
            Level::Warnings => "Warnings",
            Level::Errors => "Errors",
        }
    }
}

/// What the filter says of itself: the level is a guess.
pub const GUESSED: &str = "levels are guessed from each line's words; the log itself has none";

/// How a line reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reads {
    /// Nothing marks it.
    Plain,
    /// `warn`, `warning`.
    Warning,
    /// `error`, `fatal`, `panic`, `exception`.
    Error,
}

/// How `line` reads, by whole words in it (so `terror` is not an error).
#[must_use]
pub fn reads(line: &str) -> Reads {
    let lower = line.to_ascii_lowercase();
    let words = lower.split(|c: char| !c.is_ascii_alphanumeric());
    let mut out = Reads::Plain;
    for w in words {
        let r = match w {
            "error" | "err" | "fatal" | "panic" | "panicked" | "exception" | "critical" => {
                Reads::Error
            }
            "warn" | "warning" => Reads::Warning,
            _ => Reads::Plain,
        };
        out = out.max(r);
    }
    out
}

/// The lines shown: those containing `find` (any case; empty finds all) at `level` or above.
#[must_use]
pub fn shown<'a>(lines: &'a [String], find: &str, level: Level) -> Vec<&'a String> {
    let needle = find.trim().to_lowercase();
    lines
        .iter()
        .filter(|l| needle.is_empty() || text(l).to_lowercase().contains(&needle))
        .filter(|l| match level {
            Level::All => true,
            Level::Warnings => reads(text(l)) >= Reads::Warning,
            Level::Errors => reads(text(l)) == Reads::Error,
        })
        .collect()
}

/// What Copy puts on the clipboard: the lines shown, as the container wrote them, one per line, nothing added.
#[must_use]
pub fn copied(lines: &[&String]) -> String {
    let mut out = lines.iter().map(|l| text(l)).collect::<Vec<_>>().join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines() -> Vec<String> {
        [
            "LOG:  database system is ready",
            "WARNING:  terminating connection",
            "ERROR:  relation \"users\" does not exist",
            "a terror story, not an error-free one",
        ]
        .map(str::to_owned)
        .to_vec()
    }

    #[test]
    fn the_level_is_read_from_whole_words() {
        let l = lines();
        let r: Vec<Reads> = l.iter().map(|s| reads(s)).collect();
        assert_eq!(
            r,
            [Reads::Plain, Reads::Warning, Reads::Error, Reads::Error]
        );
        assert_eq!(reads("terrorist"), Reads::Plain);
    }

    #[test]
    fn find_and_level_narrow_and_copy_adds_nothing() {
        let l = lines();
        assert_eq!(shown(&l, "", Level::All).len(), 4);
        assert_eq!(shown(&l, "", Level::Warnings).len(), 3);
        assert_eq!(shown(&l, "USERS", Level::Errors).len(), 1);
        assert_eq!(
            copied(&shown(&l, "ready", Level::All)),
            "LOG:  database system is ready\n"
        );
        assert_eq!(copied(&[]), "");
    }

    #[test]
    fn the_engines_stamp_is_not_found_filtered_or_copied() {
        let l: Vec<String> = vec![
            "2026-12-07T11:50:01.5Z LOG:  ready".into(),
            "2026-12-07T11:50:09.0Z ERROR:  no".into(),
        ];
        assert_eq!(shown(&l, "11:50", Level::All).len(), 0);
        assert_eq!(shown(&l, "", Level::Errors).len(), 1);
        assert_eq!(
            copied(&shown(&l, "", Level::All)),
            "LOG:  ready\nERROR:  no\n"
        );
    }
}
