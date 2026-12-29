//! Whether an app writes the files itself that it is restarted for (a log, a database or something generated under its own
//! `watch`, an address that it puts into its `env_file`): it would be restarted for ever. The one place where that is
//! decided, for every kind of file.
//!
//! The system does not say who wrote a file. So the changes in a row that may be the program's own are counted, for each
//! file by itself ([`Own::next`]). The first [`FOLLOWED`] are followed at once. After them the file is held: it restarts the
//! app once it was left alone for a while, longer each time ([`QUIET`]), and in the end not at all, which a condition says.
//! So the last save of a person whose saves were taken for a program's is applied too.
//!
//! Which changes may be its own depends on what is known:
//!
//! - Nothing that was saved after the program ended is.
//! - A watched file is told by when it changes. One that a program writes changes at the same moment after each start:
//!   while it starts, or as long after as the last time. A person's saves do not. And when none of its programs wrote
//!   anything since the last look, where the system says that, it was somebody else. Such a file is followed at once also
//!   while it is held.
//! - An `env_file` is saved so seldom that every change of its variables may be, whenever it comes. Its count starts anew
//!   when the file was left alone for [`ALONE`], and when a person saved a watched file.
//!
//! A `doze restart` or `doze up` starts every count anew.

use crate::spoken::duration;
use doze_module_proto::msg::health::{Condition, Level};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A change of a watched file later than this after a start was over is not the program's doing at each start.
const SOON: Duration = Duration::from_secs(30);

/// A file that is written this soon after a start was over is written by the start.
const AT_START: Duration = Duration::from_secs(1);

/// An `env_file` that nobody changed for this long, counted from the end of the start, has no changes in a row any more.
const ALONE: Duration = Duration::from_secs(120);

/// How many changes in a row that may be the program's own are followed at once.
const FOLLOWED: usize = 3;

/// How long the file has to be left alone before the ones after that are followed, each in its turn; then none is.
const QUIET: [Duration; 3] = [Duration::from_secs(10), Duration::from_secs(60), ALONE];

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

/// What changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum What {
    /// A watched file, which has this in it now.
    Text(Print),
    /// These variables of the `env_file`, as they may be said.
    Variables(String),
}

/// The latest change of a file.
#[derive(Debug, Clone)]
pub(crate) struct Change {
    /// When it was written.
    pub(crate) at: Instant,
    /// What the disk says of that, which may keep whole seconds only; `None`: nothing.
    pub(crate) not_before: Option<Instant>,
    pub(crate) what: What,
}

/// The files that changed.
pub(crate) type Changes = BTreeMap<PathBuf, Change>;

/// A file that is held, as it is said.
#[derive(Debug, Clone)]
struct Held {
    path: PathBuf,
    /// The names of the variables, of an `env_file`.
    variables: Option<String>,
    /// It restarts the app once it was left alone for so long; `None`: not at all.
    quiet: Option<Duration>,
}

/// How the changes of one file came.
#[derive(Debug)]
struct File {
    /// It is an `env_file`.
    variables: bool,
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
    /// It is not followed at once any more, which is to be said while the program that runs has not read it.
    held: bool,
    behind: Option<Held>,
    /// Its latest wait: another change of it, or a start, ends the one before. And whether that is over.
    turn: Option<u64>,
    due: bool,
}

impl File {
    /// What came before says nothing of what comes.
    fn forgive(&mut self) {
        (self.followed, self.waited, self.held) = (0, 0, false);
    }

    /// The program that runs has it as it is.
    fn read(&mut self) {
        (self.turn, self.due, self.behind) = (None, false, None);
    }
}

/// What an instance does to its own files, as far as it shows. It outlives sleeps and restarts.
#[derive(Debug, Default)]
pub(crate) struct Own {
    files: BTreeMap<PathBuf, File>,
    /// Which start is the latest, when its program was started, and when it was over; `None`: it goes on.
    start: u64,
    began: Option<Instant>,
    over: Option<Instant>,
    /// When nothing of it ran any more: from then on it writes nothing. `None`: it runs, or is started.
    ended: Option<Instant>,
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

/// The name that the changes of `path` are counted under: a program may write another file at each start, whose name has a
/// number or a hash in it (`run-123.log`).
fn counted_as(path: &Path) -> PathBuf {
    let Some(name) = path.file_name() else {
        return path.to_owned();
    };
    let name = name.to_string_lossy();
    let (mut out, mut word) = (String::new(), String::new());
    for c in name.chars().map(Some).chain([None]) {
        if let Some(c) = c.filter(|c| c.is_alphanumeric()) {
            word.push(c);
            continue;
        }
        if word.contains(|c: char| c.is_ascii_digit()) {
            word = "#".into();
        }
        out.push_str(&std::mem::take(&mut word));
        out.extend(c);
    }
    path.with_file_name(out)
}

impl Own {
    /// A start begins, or its program is started.
    pub(crate) fn starts(&mut self, now: Instant) {
        self.start += 1;
        // What did not change in the last few starts is not written at each.
        let start = self.start;
        self.files.retain(|_, f| f.start + LATELY >= start);
        self.files.values_mut().for_each(File::read);
        (self.began, self.over, self.ended) = (Some(now), None, None);
        self.wrote = Some(0);
    }

    /// The start is over, and its programs `wrote` so much in it.
    pub(crate) fn is_over(&mut self, now: Instant, wrote: Option<u64>) {
        self.over = Some(now);
        self.wrote = wrote;
    }

    /// Nothing of it runs any more.
    pub(crate) fn ends(&mut self, now: Instant) {
        self.ended = Some(now);
    }

    /// A person starts it, or stops it.
    pub(crate) fn forgive(&mut self) {
        self.files.values_mut().for_each(File::forgive);
    }

    /// The wait `turn` of `path` is over; whether it was still its latest.
    pub(crate) fn wait_is_over(&mut self, path: &Path, turn: u64) -> bool {
        let f = self.files.get_mut(&counted_as(path));
        let f = f.filter(|f| f.turn == Some(turn));
        f.map(|f| f.due = true).is_some()
    }

    /// The program that runs has read `path` as it is, which may be otherwise than when it was followed.
    pub(crate) fn has_read(&mut self, path: &Path) {
        if let Some(f) = self.files.get_mut(&counted_as(path)) {
            f.was = None;
            f.read();
        }
    }

    /// Whether what changed at `at` changed as a part of the start.
    fn at_start(&self, at: Instant) -> bool {
        self.over
            .is_none_or(|over| at.saturating_duration_since(over) < AT_START)
    }

    /// Whether the `change` of the file `counted` as this is to be followed at once; `None`: it was no change, for a start
    /// wrote again what was there.
    fn follows(&mut self, counted: &Path, change: &Change, wrote: Option<u64>) -> Option<bool> {
        let (at, start) = (change.at, self.start);
        let print = match change.what {
            What::Text(print) => print,
            What::Variables(_) => None,
        };
        let since =
            |of: Option<Instant>| of.map_or(Duration::ZERO, |of| at.saturating_duration_since(of));
        let after = (since(self.began), since(self.over));
        let at_start = self.at_start(at);
        // One that ended may be told of a moment late.
        let after_its_end = self.ended.zip(change.not_before);
        let after_its_end = after_its_end.is_some_and(|(end, at)| at > end + LATE);
        let Some(f) = self.files.get(counted) else {
            let first = File {
                variables: matches!(change.what, What::Variables(_)),
                start,
                after,
                at,
                was: print,
                followed: 1,
                waited: 0,
                held: false,
                behind: None,
                turn: None,
                due: false,
            };
            self.files.insert(counted.to_owned(), first);
            return Some(true);
        };
        if at_start && f.start < start && print.is_some() && f.was == print && !f.due {
            let f = self.files.get_mut(counted)?;
            (f.start, f.after, f.at) = (start, after, at);
            return None;
        }
        let may_be_its_own = !after_its_end
            && match change.what {
                What::Text(_) => self.is_at_its_moment(f, at, after, wrote),
                What::Variables(_) => {
                    let last = self.over.map(|over| over.max(f.at));
                    last.is_none_or(|last| at.saturating_duration_since(last) < ALONE)
                }
            };
        let f = self.files.get_mut(counted)?;
        if std::mem::take(&mut f.due) {
            f.waited += 1;
            return Some(true);
        }
        if f.start < start {
            f.after = after;
        }
        (f.start, f.at) = (start, at);
        if !may_be_its_own {
            f.forgive();
        }
        if f.followed < FOLLOWED {
            f.followed += 1;
        } else {
            f.held = true;
        }
        f.was = print;
        Some(!f.held)
    }

    /// Whether the change of the watched file `f` at `at`, so long `after` the start began and was over, came when the
    /// changes came that the program makes, which `wrote` so much by now.
    fn is_at_its_moment(
        &self,
        f: &File,
        at: Instant,
        after: (Duration, Duration),
        wrote: Option<u64>,
    ) -> bool {
        let starting = self.over.is_none_or(|over| at <= over);
        // What was written in the start is in the reading at its end already.
        let before = if starting { Some(0) } else { self.wrote };
        let something_written = before.zip(wrote).is_none_or(|(b, now)| now > b);
        if f.start == self.start {
            // It goes on being written, or somebody saves it a good while later.
            let since = at.saturating_duration_since(f.at);
            return f.held && (something_written && since < SOON || since < AT_START);
        }
        let same = same_moment(f.after.0, after.0) || same_moment(f.after.1, after.1);
        something_written && after.1 < SOON && (starting || same)
    }

    /// What `changes` come to, now that the programs `wrote` so much; `None`: that is not known.
    pub(crate) fn next(&mut self, changes: &Changes, wrote: Option<u64>) -> Next {
        let (mut follow, mut held) = (None, Vec::new());
        let (mut counted, mut by_a_person) = (BTreeSet::new(), false);
        for (path, change) in changes {
            let file = counted_as(path);
            if !counted.insert(file.clone()) {
                continue;
            }
            match self.follows(&file, change, wrote) {
                Some(true) => {
                    follow = follow.or(Some(path));
                    let once = |f: &File| f.followed == 1 && f.waited == 0;
                    by_a_person |= matches!(change.what, What::Text(_))
                        && self.files.get(&file).is_some_and(once);
                }
                Some(false) => held.push((path, file, &change.what)),
                None => {}
            }
        }
        self.wrote = wrote;
        if by_a_person {
            let files = self.files.values_mut().filter(|f| f.variables);
            files.for_each(File::forgive);
        }
        if let Some(path) = follow {
            return Next::Restart(path.clone());
        }
        if held.is_empty() {
            return Next::Nothing;
        }
        let mut waits = Vec::new();
        for (path, file, what) in held {
            self.turns += 1;
            let wait = self.files.get_mut(&file).and_then(|f| {
                f.turn = Some(self.turns);
                let quiet = QUIET.get(f.waited).copied();
                f.behind = Some(Held {
                    path: path.clone(),
                    variables: match what {
                        What::Text(_) => None,
                        What::Variables(names) => Some(names.clone()),
                    },
                    quiet,
                });
                quiet.map(|q| (q, self.turns))
            });
            waits.push((path.clone(), wait));
        }
        Next::Held(waits)
    }

    /// What the instance `name` says of the files that are held, whose latest text the program that runs has not read: one
    /// condition for its watched files and one for its `env_file`.
    pub(crate) fn behind(&self, name: &str) -> Vec<Condition> {
        let kinds = [false, true].into_iter();
        kinds
            .filter_map(|variables| self.held(variables))
            .map(|h| h.condition(name))
            .collect()
    }

    /// The same of one that failed, whose program has none: for each kind how the words begin, and the words.
    pub(crate) fn besides(&self) -> [(&'static str, Option<String>); 2] {
        [true, false].map(|variables| {
            let words = self.held(variables).map(Held::besides);
            (if variables { ITS_ENV_FILE } else { ITS_FILE }, words)
        })
    }

    fn held(&self, variables: bool) -> Option<&Held> {
        let mut all = self.files.values().filter_map(|f| f.behind.as_ref());
        all.find(|h| h.variables.is_some() == variables)
    }
}

/// How the words begin that are added to why it failed.
const ITS_ENV_FILE: &str = "its env_file";
const ITS_FILE: &str = "its watched file";

impl Held {
    /// How the file is called in a sentence.
    fn called(&self) -> String {
        if self.variables.is_some() {
            return ITS_ENV_FILE.into();
        }
        let file = self.path.file_name().unwrap_or(self.path.as_os_str());
        file.to_string_lossy().into_owned()
    }

    fn condition(&self, name: &str) -> Condition {
        let (id, older) = match self.variables {
            None => ("behind_own_files", "files"),
            Some(_) => ("behind_env_file", "variables"),
        };
        let (file, path) = (self.called(), self.path.display());
        Condition {
            id: id.into(),
            level: Some(Level::Warn),
            title: match self.quiet {
                Some(quiet) => format!(
                    "runs with older {older}: {file} changed after each of its last starts, and it is restarted once that is left alone for {} (doze restart {name} does it now)",
                    duration(quiet)
                ),
                None => format!(
                    "runs with older {older}: {file} changes after each of its starts (doze restart {name})"
                ),
            },
            detail: match &self.variables {
                None => format!("{path}: if the program writes it itself, leave it out of watch"),
                Some(names) => format!("{path}: {names}"),
            },
            fix: None,
            doc: None,
        }
    }

    fn besides(&self) -> String {
        let file = match self.variables {
            None => format!("{ITS_FILE} {}", self.called()),
            Some(_) => ITS_ENV_FILE.into(),
        };
        match self.quiet {
            Some(quiet) => format!(
                "{file} changed during its last starts; the next try is once that is left alone for {}",
                duration(quiet)
            ),
            None => {
                format!(
                    "{file} changes during each of its starts, and it is not started for that again"
                )
            }
        }
    }
}

#[cfg(test)]
#[path = "own_files_tests.rs"]
mod tests;
