//! Whether an app writes the files itself that it is restarted for (a log, a database or something generated under its own
//! `watch`, an address that it puts into its `env_file`): it would be restarted for ever. The one place where that is
//! decided, for every kind of file.
//!
//! A save is followed, unless there is evidence that this app wrote this file: an app that is restarted too often costs less
//! than code that does not run. What counts as evidence depends on the file:
//!
//! - A watched file that a program of the app has open for writing is its own ([`doze_os::meters::writes_to`]), and so is the
//!   journal of such a file. Its changes are none.
//! - Whatever else it does, a long row of restarts, each for a change right after the start before, gets slower ([`storm`]).
//! - One that it writes and closes shows by when it changes, over a row of starts ([`moments`]). Those that come or go have one row
//!   for each folder and ending, for they may have another name each time.
//! - An `env_file` is saved so seldom that every change of its variables may be its own ([`count`]).
//! - Nothing that was saved after the program ended is, and no watched file while none of its programs wrote anything.
//!
//! What is held is said ([`said`]). A `doze restart` or `doze up` starts every count anew.

use doze_module_proto::msg::health::Condition;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod count;
mod moments;
mod said;
#[path = "own_files/storm.rs"]
mod storm;
use count::Count;
use moments::{After, Moments};
use said::{Held, ITS_ENV_FILE, ITS_FILE, When};
use storm::{Late, Storm};

/// A file that is written this soon after a start was over is written by the start.
const AT_START: Duration = Duration::from_secs(1);

/// For how many starts a file that does not change is kept in mind.
const LATELY: u64 = 6;

/// What a busy machine is late by; on Windows, where files are looked at once a second, what a look is late by.
const LATE: Duration = Duration::from_millis(if cfg!(windows) { 1500 } else { 300 });

/// What the disk says of one write, asked twice, is no further apart.
const SAME_WRITE: Duration = Duration::from_millis(50);

/// A sum over what a file has in it, which may be secrets: it is not printed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sum(pub(crate) [u8; 32]);

impl std::fmt::Debug for Sum {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sum")
    }
}

/// What a file has in it, as a print; `None`: not known.
pub(crate) type Print = Option<Sum>;

/// What changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum What {
    /// A watched file, which has this in it now.
    Text(Print),
    /// These variables of the `env_file`, as they may be said, and a print of all it has.
    Variables(String, Print),
}

/// What happened to a file since that was looked at last.
#[derive(Debug, Clone)]
pub(crate) struct Change {
    /// When it was first written.
    pub(crate) at: Instant,
    /// It was seen to change more than once.
    pub(crate) again: bool,
    /// What the disk says of when it was written last, which may keep whole seconds only; `None`: nothing.
    pub(crate) not_before: Option<Instant>,
    /// It was not there before, or is gone: the folder it came to or went from.
    pub(crate) place: Option<PathBuf>,
    /// It is not there any more.
    pub(crate) gone: bool,
    pub(crate) what: What,
}

/// The files that changed.
pub(crate) type Changes = BTreeMap<PathBuf, Change>;

/// How the changes of a file came before.
#[derive(Debug)]
enum Before {
    Text(Moments),
    Variables(Count),
}

/// What is known of one file.
#[derive(Debug)]
struct File {
    before: Before,
    /// The start it changed after last, and when the disk said that was.
    start: u64,
    on_disk: Option<Instant>,
    /// What it had in it when that change was followed, if the program has read that.
    was: Print,
    /// It is not followed at once, which is to be said while the program that runs has not read it.
    behind: Option<Held>,
    /// Its latest wait: a start ends it. And whether that is over.
    turn: Option<u64>,
    due: bool,
}

impl File {
    fn new(what: &What) -> File {
        File {
            before: match what {
                What::Text(_) => Before::Text(Moments::default()),
                What::Variables(..) => Before::Variables(Count::default()),
            },
            start: 0,
            on_disk: None,
            was: None,
            behind: None,
            turn: None,
            due: false,
        }
    }

    fn forgive(&mut self) {
        match &mut self.before {
            Before::Text(m) => m.forgive(),
            Before::Variables(c) => c.forgive(),
        }
    }

    /// The program that runs has it as it is.
    fn read(&mut self) {
        (self.turn, self.due, self.behind) = (None, false, None);
        if let Before::Variables(c) = &mut self.before {
            c.read();
        }
    }

    /// A restart for it waits, whatever happens to it.
    fn waits(&self) -> bool {
        let when = self.behind.as_ref().map(|h| h.when);
        matches!(when, Some(When::In(_)))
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
    /// The files that changed since the start and that its programs have open for writing.
    open: BTreeSet<PathBuf>,
    /// The files that came or went since the start, each with the name that it is counted under.
    came: BTreeMap<PathBuf, PathBuf>,
    storm: Storm,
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

/// What one change comes to.
enum Verdict {
    /// It is none: a start wrote again what was there.
    None,
    Follow,
    /// The restart that waits already is for this one too.
    Waits,
    Hold(When),
}

/// The name that the changes of `path` are counted under. A program may write another log at each start, with a number or a
/// date at the end (`run-123.log`, `app.log.1`): those are one. So is what a database makes beside its file and takes away again
/// (`x.db-journal`), which is seen now and then only, at no moment of its own. Every other file is itself, for somebody may
/// save it: `s3.ts` is not `i18n.ts`.
fn counted_as(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let ends = |c: char| c.is_ascii_digit() || "-_.".contains(c);
    if let Some((stem, more)) = name.split_once(".log")
        && more.trim_end_matches(".gz").chars().all(ends)
    {
        return path.with_file_name(format!("{}.log", stem.trim_end_matches(ends)));
    }
    let mut beside = ["-journal", "-wal", "-shm"].iter();
    match beside.find_map(|b| name.strip_suffix(b)) {
        Some(of) => path.with_file_name(of),
        None => path.to_owned(),
    }
}

/// The name for all files with the ending of `path` that come to `place` or go from there. A program may make one with
/// another name at each start (`out-1798580376.json`, `build-19f3a.js`), and no part of the name says that it is made so. Once such a
/// file was there when a program started, it is itself. The first after a start is told apart from the `others`: what somebody
/// adds beside the one that the program makes has nothing to do with its moments. An ending may be another one each time too
/// (`core.4711`, `state.json.19f3a`): one with a digit in it is left out.
fn that_came(place: &Path, path: &Path, which: &str) -> PathBuf {
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    let anew = ending.chars().any(|c| c.is_ascii_digit());
    let ending = if anew { "*" } else { &*ending };
    place.join(format!("*.{ending}/{which}"))
}

/// A file to look at again: after so long, if this turn is still its latest then.
type ToWait = (PathBuf, Option<(Duration, u64)>);

/// A change to hold: its path, the name that it is counted under, what it is and for how long.
type ToHold<'a> = (&'a PathBuf, PathBuf, &'a What, When);

impl What {
    /// The names of the variables, of an `env_file`.
    fn names(&self) -> Option<String> {
        match self {
            What::Text(_) => None,
            What::Variables(names, _) => Some(names.clone()),
        }
    }
}

impl Own {
    /// The name that the changes of `path` are counted under.
    fn counted(&self, path: &Path) -> PathBuf {
        let came = self.came.get(path).cloned();
        came.unwrap_or_else(|| counted_as(path))
    }

    /// A start begins, or its program is started.
    pub(crate) fn starts(&mut self, now: Instant) {
        self.start += 1;
        // What did not change in the last few starts is not written at each.
        let start = self.start;
        self.files.retain(|_, f| f.start + LATELY >= start);
        let another = self.over.and(self.began);
        let since = another.map(|began| now.saturating_duration_since(began));
        for f in self.files.values_mut() {
            f.read();
            match (&mut f.before, since) {
                (Before::Text(m), Some(since)) => m.starts(since),
                (Before::Variables(c), _) => c.starts(),
                (Before::Text(_), None) => {}
            }
        }
        self.open.clear();
        self.came.clear();
        self.storm.starts();
        (self.began, self.over, self.ended) = (Some(now), None, None);
        self.wrote = Some(0);
    }

    /// The start is over, and its programs `wrote` so much in it.
    pub(crate) fn is_over(&mut self, now: Instant, wrote: Option<u64>) {
        self.over = Some(now);
        self.wrote = wrote;
    }

    /// Whether what was seen `at` this time was seen since the program was started.
    pub(crate) fn is_since_the_start(&self, at: Instant) -> bool {
        self.began.is_some_and(|began| at >= began)
    }

    /// Nothing of it runs any more.
    pub(crate) fn ends(&mut self, now: Instant) {
        self.ended = Some(now);
    }

    /// A person starts it, or stops it.
    pub(crate) fn forgive(&mut self) {
        self.files.values_mut().for_each(File::forgive);
        self.storm.forgive();
    }

    /// The wait `turn` of `path` is over; whether it was still its latest.
    pub(crate) fn wait_is_over(&mut self, path: &Path, turn: u64) -> bool {
        if self.storm.is_over(turn) {
            return true;
        }
        let file = self.counted(path);
        let f = self.files.get_mut(&file);
        let f = f.filter(|f| f.turn == Some(turn));
        f.map(|f| f.due = true).is_some()
    }

    /// The program that runs has read `path` as it is, which may be otherwise than when it was followed.
    pub(crate) fn has_read(&mut self, path: &Path) {
        self.changed_before_the_start(path);
        let file = self.counted(path);
        if let Some(f) = self.files.get_mut(&file) {
            f.read();
        }
    }

    /// `path` changed, and a program that runs has it open for writing.
    pub(crate) fn has_open(&mut self, path: PathBuf) {
        self.has_read(&path);
        self.open.insert(path);
    }

    /// Those that changed and are not followed for that.
    pub(crate) fn open(&self) -> Vec<PathBuf> {
        self.open.iter().cloned().collect()
    }

    /// `path` changed after it was followed and before the program was started: that has read something else than was followed.
    pub(crate) fn changed_before_the_start(&mut self, path: &Path) {
        let file = self.counted(path);
        if let Some(f) = self.files.get_mut(&file) {
            f.was = None;
        }
    }

    /// Whether what was written last at `at` was written after the program ended.
    fn after_its_end(&self, at: Option<Instant>) -> bool {
        // One that ended may be told of a moment late.
        let both = self.ended.zip(at);
        both.is_some_and(|(end, at)| at > end + LATE)
    }

    /// What the `change` of the file `counted` as this comes to.
    fn verdict(&mut self, counted: &Path, change: &Change, wrote: Option<u64>) -> Verdict {
        let (at, start) = (change.at, self.start);
        let after_its_end = self.after_its_end(change.not_before);
        let since = |of: Option<Instant>| of.map_or(Duration::ZERO, |of| at.duration_since(of));
        let after = After {
            at,
            last: change.not_before.map_or(at, |last| last.max(at)),
            began: since(self.began),
            over: since(self.over),
        };
        // What was written in the start is in the reading at its end already.
        let starting = self.over.is_none_or(|over| at <= over);
        let before = if starting { Some(0) } else { self.wrote };
        // To remove a file writes nothing.
        let nothing_written = !change.gone && before.zip(wrote).is_some_and(|(b, now)| now <= b);
        let over = self.over;
        let came = self.came.values().any(|c| c == counted);
        let new = || File::new(&change.what);
        let f = self.files.entry(counted.to_owned()).or_insert_with(new);
        let first = std::mem::replace(&mut f.start, start) < start;
        let on_disk = std::mem::replace(&mut f.on_disk, change.not_before);
        let on_disk = on_disk.zip(change.not_before);
        // Looked at again when its wait was over, it may be as it was.
        let another = first || on_disk.is_none_or(|(was, now)| now > was + SAME_WRITE);
        let waits = f.waits();
        let due = std::mem::take(&mut f.due);
        f.turn = f.turn.filter(|_| !due);
        let was = f.behind.take_if(|_| due);
        match (&mut f.before, &change.what) {
            (Before::Text(m), What::Text(print)) => {
                // Two writes may have one time, on a disk that keeps whole seconds.
                let another = another || print.zip(f.was).is_some_and(|(now, was)| now != was);
                if !another && !due {
                    return Verdict::None;
                }
                // Another file with the same in it is another one.
                let print = print.filter(|_| !came);
                let same = print.is_some() && f.was == print;
                if same && first && !change.again && after.over < AT_START {
                    return Verdict::None;
                }
                f.was = print;
                if another && (after_its_end || nothing_written) {
                    m.forgive();
                } else if another && waits {
                    if !m.meanwhile(after) {
                        return Verdict::Follow;
                    }
                    if !due {
                        return Verdict::Waits;
                    }
                }
                if due {
                    if was.is_some_and(|h| matches!(h.when, When::Quiet(_))) {
                        m.is_quiet();
                    }
                    return Verdict::Follow;
                }
                m.change(after).map_or(Verdict::Follow, Verdict::Hold)
            }
            (Before::Variables(c), What::Variables(_, print)) => {
                if due {
                    c.waited();
                    return Verdict::Follow;
                }
                if after_its_end {
                    c.forgive();
                }
                c.change(at, over, *print)
                    .map_or(Verdict::Follow, Verdict::Hold)
            }
            // The block names another file as its `env_file` now.
            _ => {
                *f = new();
                Verdict::Follow
            }
        }
    }

    /// Where `path` came or went, it is counted with the others that do.
    fn comes_or_goes(&mut self, path: &Path, change: &Change) {
        if let (Some(place), What::Text(_)) = (&change.place, &change.what)
            && counted_as(path) == path
        {
            let first = that_came(place, path, "first");
            let others = self.came.values().any(|c| *c == first);
            let which = match (change.gone, others) {
                (true, _) => "gone",
                (false, false) => "first",
                (false, true) => "others",
            };
            let name = || that_came(place, path, which);
            self.came.entry(path.to_owned()).or_insert_with(name);
        }
    }

    /// How long after the start `change` came, if that was not with it, or right after it.
    fn is_late(&self, change: &Change) -> Option<Late> {
        let since = |of: Option<Instant>| of.and_then(|of| change.at.checked_duration_since(of));
        let began = since(self.began)?;
        let over = since(self.over).unwrap_or(began);
        (began.min(over) > storm::SOON).then_some(Late { began, over })
    }

    /// The restart for the `change` of `path`, when it has to wait: one of a long row of them.
    fn hold_in_storm(&mut self, path: &Path, change: &Change, late: bool) -> Option<ToWait> {
        let when = self.storm.restarts(late)?;
        self.turns += 1;
        let held = Held {
            path: path.to_owned(),
            came: false,
            variables: change.what.names(),
            when,
        };
        Some(self.storm.waits_for(held, self.turns))
    }

    /// What `changes` come to, now that the programs `wrote` so much; `None`: that is not known.
    pub(crate) fn next(&mut self, changes: &Changes, wrote: Option<u64>) -> Next {
        if let Some(path) = self.storm.due() {
            return Next::Restart(path);
        }
        let (mut follow, mut held) = (None, Vec::new());
        let mut late = Vec::new();
        let (mut counted, mut by_a_person) = (BTreeSet::new(), false);
        let (mut followed, mut waited) = (BTreeSet::new(), None);
        for (path, change) in changes {
            self.comes_or_goes(path, change);
            let file = self.counted(path);
            // Two logs of one name: what the first comes to is for both, unless it was no change at all.
            if counted.contains(&file) {
                continue;
            }
            let wait = self.files.get(&file).filter(|f| f.due);
            let wait = wait.and_then(|f| Some(f.behind.as_ref()?.when));
            let verdict = self.verdict(&file, change, wrote);
            if !matches!(verdict, Verdict::None) {
                counted.insert(file.clone());
            }
            if matches!(verdict, Verdict::Follow | Verdict::Waits) {
                late.extend(self.is_late(change));
            }
            match verdict {
                Verdict::Follow => {
                    waited = waited.or(wait);
                    followed.insert(file.clone());
                    follow = follow.or(Some(path));
                    let is_new = |f: &File| matches!(&f.before, Before::Text(m) if m.is_new());
                    by_a_person |= self.files.get(&file).is_some_and(is_new);
                }
                Verdict::Hold(when) => held.push((path, file, &change.what, when)),
                Verdict::None | Verdict::Waits => {}
            }
        }
        self.wrote = wrote;
        if by_a_person {
            for f in self.files.values_mut() {
                if let Before::Variables(c) = &mut f.before {
                    c.forgive();
                }
            }
        }
        if self.storm.waits() {
            let quiet = self.storm.is_late(&late, self.turns + 1);
            self.turns += u64::from(quiet.is_some());
            let mut waits = self.hold(held);
            waits.extend(quiet);
            return if waits.is_empty() {
                Next::Nothing
            } else {
                Next::Held(waits)
            };
        }
        if let Some(path) = follow {
            // One that waited already was no storm.
            let in_storm = match waited {
                None => self.hold_in_storm(path, &changes[path], !late.is_empty()),
                Some(_) => None,
            };
            for (file, f) in &mut self.files {
                // One whose wait began with that one's would be the reason a moment later.
                let as_long = waited.is_some() && f.behind.as_ref().map(|h| h.when) == waited;
                if let Before::Text(m) = &mut f.before {
                    // The wait of a storm is as long each time, and so proves nothing.
                    m.restarted(in_storm.is_none() && (followed.contains(file) || as_long));
                }
            }
            return in_storm.map_or_else(|| Next::Restart(path.clone()), |w| Next::Held(vec![w]));
        }
        if held.is_empty() {
            return Next::Nothing;
        }
        Next::Held(self.hold(held))
    }

    /// Holds these changes: each with how long it waits, and its turn.
    fn hold(&mut self, held: Vec<ToHold<'_>>) -> Vec<ToWait> {
        let mut waits = Vec::new();
        for (path, file, what, when) in held {
            self.turns += 1;
            if let Some(f) = self.files.get_mut(&file) {
                f.turn = Some(self.turns);
                f.behind = Some(Held {
                    path: path.clone(),
                    came: self.came.contains_key(path),
                    variables: what.names(),
                    when,
                });
            }
            let wait = match when {
                When::In(wait) | When::Quiet(wait) => Some((wait, self.turns)),
                When::Never | When::InRow(..) => None,
            };
            waits.push((path.clone(), wait));
        }
        waits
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
        let all = self.files.values().filter_map(|f| f.behind.as_ref());
        let mut all = self.storm.held().into_iter().chain(all);
        all.find(|h| h.variables.is_some() == variables)
    }
}

#[cfg(test)]
#[path = "own_files/tests.rs"]
mod tests;
