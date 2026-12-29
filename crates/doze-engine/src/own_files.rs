//! Whether an app writes the files itself that it is restarted for (a log, a database or something generated under its own
//! `watch`): it would be restarted for ever.
//!
//! The system does not say who wrote a file, so it is told by when the changes come, for each file by itself. One that a
//! program writes changes at the same moment after each start: while it starts, or as long after as the last time. A
//! person's saves do not. And when none of its programs wrote anything since the last look, where the system says that, it
//! was somebody else. After [`FOLLOWED`] such changes in a row the file is held: a change of it alone restarts nothing
//! until the file is left alone for a while, and in the end nothing at all, which a condition says. Any other file restarts
//! the app at once, and so does the held one when it changes at another moment. So one who saves often is followed, and
//! the last save is applied also when their saves were taken for a program's.

use doze_module_proto::msg::health::{Condition, Level};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A change later than this after a start was over is not the program's doing at each start.
const SOON: Duration = Duration::from_secs(30);

/// A file that is written this soon after a start was over is written by the start.
const AT_START: Duration = Duration::from_secs(1);

/// How many changes in a row that look like the program's own are followed at once.
const FOLLOWED: usize = 3;

/// How long the file has to be left alone before the ones after that are followed, each in its turn; then none is.
const QUIET: [Duration; 2] = [Duration::from_secs(10), Duration::from_secs(60)];

/// For how many starts a file that does not change is kept in mind.
const LATELY: u64 = 6;

/// What a busy machine is late by; on Windows, where files are looked at once a second, what a look is late by.
const LATE: Duration = Duration::from_millis(if cfg!(windows) { 1500 } else { 300 });

/// How far apart two changes, each so long after its start, are the same moment: a sixteenth, or [`LATE`].
fn same_moment(a: Duration, b: Duration) -> bool {
    a.abs_diff(b) <= (a / 16).max(LATE)
}

/// What a file has in it, as a print; `None`: not known.
pub(crate) type Print = Option<[u8; 32]>;

/// The files that changed: when each did, and what is in it now.
pub(crate) type Changes = BTreeMap<PathBuf, (Instant, Print)>;

/// How the changes of one file came.
#[derive(Debug)]
struct File {
    /// The start it changed after last, how long after that began and after it was over, and when.
    start: u64,
    after: (Duration, Duration),
    at: Instant,
    /// What it had in it when that change was followed.
    was: Print,
    /// How many changes in a row were followed at once that may be the program's own.
    followed: usize,
    /// How many of those after them were, once the file was left alone.
    waited: usize,
    /// It is not followed at once any more.
    held: bool,
    /// Its latest wait: another change of it, or a start, ends the one before. And whether that is over.
    turn: Option<u64>,
    due: bool,
}

/// What an instance does to its own files, as far as it shows. It outlives sleeps and restarts.
#[derive(Debug, Default)]
pub(crate) struct Own {
    files: BTreeMap<PathBuf, File>,
    /// Which start is the latest, when its program was started, and when it was over; `None`: it goes on.
    start: u64,
    began: Option<Instant>,
    over: Option<Instant>,
    /// How much its programs had written when that was looked at last.
    wrote: Option<u64>,
    /// How many waits there were.
    turns: u64,
}

/// What is to be done about changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Next {
    Nothing,
    /// Restart, for this file.
    Restart(PathBuf),
    /// These files are held. Look at each again after this long, if this wait is still its latest then; `None`: not at
    /// all.
    Held(Vec<(PathBuf, Option<(Duration, u64)>)>),
}

impl Own {
    /// A start begins, or its program is started.
    pub(crate) fn starts(&mut self, now: Instant) {
        self.start += 1;
        // What did not change in the last few starts is not written at each.
        let start = self.start;
        self.files.retain(|_, f| f.start + LATELY >= start);
        for f in self.files.values_mut() {
            (f.turn, f.due) = (None, false);
        }
        (self.began, self.over) = (Some(now), None);
        self.wrote = Some(0);
    }

    /// The start is over, however it went, and its programs `wrote` so much in it.
    pub(crate) fn is_over(&mut self, now: Instant, wrote: Option<u64>) {
        self.over = Some(now);
        self.wrote = wrote;
    }

    /// The wait `turn` of `path` is over; whether it was still its latest.
    pub(crate) fn wait_is_over(&mut self, path: &Path, turn: u64) -> bool {
        let f = self.files.get_mut(path).filter(|f| f.turn == Some(turn));
        f.map(|f| f.due = true).is_some()
    }

    /// The program that runs has read `path` as it is, which may be otherwise than when it was followed.
    pub(crate) fn has_read(&mut self, path: &Path) {
        if let Some(f) = self.files.get_mut(path) {
            f.was = None;
        }
    }

    /// Whether what changed at `at` changed as a part of the start.
    fn at_start(&self, at: Instant) -> bool {
        self.over
            .is_none_or(|over| at.saturating_duration_since(over) < AT_START)
    }

    /// Whether the change of `path` at `at` is to be followed at once; `None`: it was no change, for a start wrote again
    /// what was there.
    fn follows(
        &mut self,
        path: &Path,
        (at, print): (Instant, Print),
        wrote: Option<u64>,
    ) -> Option<bool> {
        let at_start = self.at_start(at);
        let starting = self.over.is_none_or(|over| at <= over);
        // What was written in the start is in the reading at its end already.
        let before = if starting { Some(0) } else { self.wrote };
        let may_be_its_own = before.zip(wrote).is_none_or(|(b, now)| now > b);
        let soon = self
            .over
            .is_none_or(|over| at.saturating_duration_since(over) < SOON);
        let since =
            |of: Option<Instant>| of.map_or(Duration::ZERO, |of| at.saturating_duration_since(of));
        let after = (since(self.began), since(self.over));
        let start = self.start;
        let Some(f) = self.files.get_mut(path) else {
            let first = File {
                start,
                after,
                at,
                was: print,
                followed: 1,
                waited: 0,
                held: false,
                turn: None,
                due: false,
            };
            self.files.insert(path.to_owned(), first);
            return Some(true);
        };
        if std::mem::take(&mut f.due) {
            f.waited += 1;
            return Some(true);
        }
        if at_start && f.start < start && print.is_some() && f.was == print {
            (f.start, f.after, f.at) = (start, after, at);
            return None;
        }
        let since = at.saturating_duration_since(f.at);
        let again = if f.start == start {
            // It goes on being written, or somebody saves it a good while later.
            f.held && (may_be_its_own && since < SOON || since < AT_START)
        } else {
            let same = same_moment(f.after.0, after.0) || same_moment(f.after.1, after.1);
            may_be_its_own && soon && (starting || same)
        };
        if f.start < start {
            f.after = after;
        }
        (f.start, f.at) = (start, at);
        if !again {
            (f.followed, f.waited, f.held) = (1, 0, false);
        } else if f.followed < FOLLOWED {
            f.followed += 1;
        } else {
            f.held = true;
        }
        f.was = print;
        Some(!f.held)
    }

    /// What `changes` come to, now that the programs `wrote` so much; `None`: that is not known.
    pub(crate) fn next(&mut self, changes: &Changes, wrote: Option<u64>) -> Next {
        let (mut follow, mut held) = (None, Vec::new());
        for (path, (at, print)) in changes {
            match self.follows(path, (*at, *print), wrote) {
                Some(true) => follow = follow.or(Some(path)),
                Some(false) => held.push(path),
                None => {}
            }
        }
        self.wrote = wrote;
        if let Some(path) = follow {
            return Next::Restart(path.clone());
        }
        if held.is_empty() {
            return Next::Nothing;
        }
        let mut waits = Vec::new();
        for path in held {
            self.turns += 1;
            let wait = self.files.get_mut(path).and_then(|f| {
                f.turn = Some(self.turns);
                QUIET.get(f.waited).map(|q| (*q, self.turns))
            });
            waits.push((path.clone(), wait));
        }
        Next::Held(waits)
    }
}

/// What an instance says whose file `path` is held: whether it is restarted once more when that is left alone.
pub(crate) fn condition(name: &str, path: &Path, once_more: bool) -> Condition {
    let file = path.file_name().unwrap_or(path.as_os_str());
    let file = file.to_string_lossy();
    Condition {
        id: "behind_own_files".into(),
        level: Some(Level::Warn),
        title: if once_more {
            format!(
                "runs with older files: {file} changed after each of its last starts, and it is restarted when that stops"
            )
        } else {
            format!(
                "runs with older files: {file} changes each time it starts (doze restart {name})"
            )
        },
        detail: format!(
            "{}: if the program writes it itself, leave it out of watch",
            path.display()
        ),
        fix: None,
        doc: None,
    }
}

#[cfg(test)]
#[path = "own_files_tests.rs"]
mod tests;
