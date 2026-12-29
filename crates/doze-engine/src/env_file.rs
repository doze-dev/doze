//! The `env_file` of an app or a service: what its program got of it, and whether a save of it counts.
//!
//! A program reads its variables when it is started, so one that runs goes on with the old ones after an edit. A save counts
//! when it gives the program a variable that it does not have, takes one away, or changes one: not a comment, not a file
//! that is written again as it was, and not a variable that the block's `env` sets anyway. A file that is gone, or cannot be
//! read, says nothing: an editor may be about to write it.
//!
//! The values are secrets: they are compared here, and no text says one, nor a name that may be a part of one
//! ([`doze_os::dotenv::said`]).
//!
//! A program may write its own `env_file`, soon after each start or long after it, and nothing on this side tells that from a
//! person who saves once after each start. So the changes in a row are counted ([`Given::next`]): the first few are followed at
//! once, those after them when the file was left alone for a while, longer each time. After the last of these waits a change is
//! only left out when it came as long after the start as the changes after the starts before it: that is a program, for the waits
//! put a person's saves out of step. Its condition says so. The count starts anew once the file was left alone for [`ALONE`], or
//! a person did something else: a restart, an `up`, a save of another file, or of this one while nothing runs that could have
//! written it.

use crate::engine::Engine;
use crate::stack::{Kind, Service};
use crate::watch::{Before, Set};
use doze_module_proto::msg::health::{Condition, Level};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// A file that nobody changed for this long, counted from the end of the start, has no changes in a row any more.
const ALONE: Duration = Duration::from_secs(120);

/// How many changes in a row are followed at once. A program that writes another value into its own
/// `env_file` at each start (the address of a tunnel) would be started again for ever.
const FOLLOWED: usize = 3;

/// How long the file has to be left alone before the ones after that are followed, each in its turn, and the last wait for all
/// that come then. A person who saves often gets the last one so, whatever the time between two saves: with
/// more than the longest of these they are no changes in a row.
const QUIET: [Duration; 3] = [Duration::from_secs(10), Duration::from_secs(60), ALONE];

/// How many starts before this one have to have had a change as late as this one's for it to be a program's.
/// As many as come before the last wait is over, so that a person's saves hardly ever do it by chance.
const ALIKE: usize = 6;

/// The most changes after one start that are looked at so: nobody can say that of more.
const KEPT: usize = 16;

/// What the latest start of an instance got of its `env_file`, and how the changes since came.
#[derive(Default)]
pub(crate) struct Given {
    /// `None`: the start did not come so far.
    vars: Option<BTreeMap<String, String>>,
    /// The file before that start read it, or, until then, before the start began.
    before: Option<Before>,
    /// When that start was over; `None`: it goes on.
    over: Option<Instant>,
    /// When the program of the latest start ended, or that start failed.
    ended: Option<SystemTime>,
    /// When it was last changed, or started again for that.
    changed: Option<Instant>,
    /// How many changes in a row were followed at once.
    followed: usize,
    /// How many of those after them were, once the file was left alone.
    waited: usize,
    /// How long after the end of each of the last starts the file changed, each change of it; the latest start is last. One with
    /// no change is not among those before it.
    after: Vec<Vec<Duration>>,
    /// The variables of the latest change: seen again after the same start, they are no other one.
    seen: Option<BTreeMap<String, String>>,
    /// That change was left out as a program's own.
    left_out: bool,
    /// Which wait is the latest: another change, or a start, ends the one before.
    turn: u64,
    /// The latest wait is over.
    due: bool,
}

/// How the words begin that are added to why it failed.
const BESIDES: &str = "its env_file";

/// What is to be done about a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    Nothing,
    Restart,
    /// Look again after this long, if this wait is still the latest then.
    Wait(Duration, u64),
}

impl std::fmt::Debug for Given {
    /// Without the values, and the names, which may be parts of one.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Given")
            .field("vars", &self.vars.as_ref().map(BTreeMap::len))
            .field("followed", &self.followed)
            .field("waited", &self.waited)
            .finish_non_exhaustive()
    }
}

impl Given {
    /// A start begins, with the file as it was `before`.
    pub(crate) fn starts(&mut self, before: Option<Before>) {
        self.before = before;
        (self.vars, self.over, self.ended) = (None, None, None);
        (self.seen, self.left_out) = (None, false);
        if self.after.last().is_some_and(|last| !last.is_empty()) {
            self.after.push(Vec::new());
            let gone = self.after.len().saturating_sub(ALIKE + 1);
            self.after.drain(..gone);
        }
        self.leave();
    }

    /// The program is started with these, read from the file as it was `before`.
    pub(crate) fn given(&mut self, vars: BTreeMap<String, String>, before: Option<Before>) {
        self.vars = Some(vars);
        self.before = before.map(Before::for_comparing);
    }

    /// The program was given its variables.
    pub(crate) fn has_read(&self) -> bool {
        self.vars.is_some()
    }

    pub(crate) fn before(&self) -> Option<Before> {
        self.before.clone()
    }

    /// The start is over, however it went.
    pub(crate) fn is_over(&mut self, now: Instant) {
        self.over = Some(now);
    }

    /// Nothing of it runs any more: from now on it writes nothing.
    pub(crate) fn ends(&mut self, now: SystemTime) {
        self.ended = Some(now);
    }

    /// Whether what was `saved` then is no program's doing: nothing ran by then.
    fn is_a_persons(&self, saved: Option<SystemTime>) -> bool {
        saved.zip(self.ended).is_some_and(|(at, end)| at > end)
    }

    /// A person stops it, or starts it again: what came before says nothing of what comes.
    pub(crate) fn forgive(&mut self) {
        (self.followed, self.waited) = (0, 0);
        self.after.clear();
    }

    /// Notes a change, this long after the end of the start. Whether each of the starts before it had the same changes so far, as
    /// long after them.
    fn is_as_before(&mut self, after: Duration) -> bool {
        if self.after.is_empty() {
            self.after.push(Vec::new());
        }
        let Some((this, before)) = self.after.split_last_mut() else {
            return false;
        };
        if this.len() == KEPT {
            return false;
        }
        this.push(after);
        let same = |old: &Vec<Duration>| {
            let pairs = old.iter().zip(this.iter());
            old.len() >= this.len() && pairs.into_iter().all(|(a, b)| are_alike(*a, *b))
        };
        before.len() == ALIKE && before.iter().all(same)
    }

    /// Nothing waits any more.
    fn leave(&mut self) {
        self.turn += 1;
        self.due = false;
    }

    /// The wait `turn` is over; whether it was still the latest.
    pub(crate) fn wait_is_over(&mut self, turn: u64) -> bool {
        self.due = self.turn == turn;
        self.due
    }

    /// Those whose value is another in `now`, or that are in one of the two only: each with the value it has there, or had.
    fn differing<'a>(&'a self, now: &'a BTreeMap<String, String>) -> Vec<(&'a str, &'a str)> {
        static NONE: BTreeMap<String, String> = BTreeMap::new();
        let then = self.vars.as_ref().unwrap_or(&NONE);
        let gone = then.iter().filter(|(name, _)| !now.contains_key(*name));
        let other = now.iter().filter(|(name, v)| then.get(*name) != Some(v));
        let all = other.chain(gone);
        all.map(|(name, v)| (name.as_str(), v.as_str())).collect()
    }

    /// What a change to `vars`, which is there `now`, comes to.
    fn next(&mut self, now: Instant, vars: BTreeMap<String, String>) -> Next {
        let another = self.seen.as_ref() != Some(&vars);
        self.seen = Some(vars);
        self.left_out &= !another;
        if self.left_out {
            return Next::Nothing;
        }
        let last = self.changed.replace(now).max(self.over);
        let over = self.over.unwrap_or(now);
        if std::mem::take(&mut self.due) {
            self.waited += 1;
            return Next::Restart;
        }
        let alone = |last: Instant| now.saturating_duration_since(last) >= ALONE;
        if self.over.is_some() && last.is_some_and(alone) {
            self.forgive();
        }
        let as_before = another && self.is_as_before(now.saturating_duration_since(over));
        if self.followed < FOLLOWED {
            self.followed += 1;
            return Next::Restart;
        }
        self.leave();
        match QUIET.get(self.waited) {
            Some(quiet) => Next::Wait(*quiet, self.turn),
            None if as_before => {
                self.left_out = true;
                Next::Nothing
            }
            None => Next::Wait(ALONE, self.turn),
        }
    }
}

/// The `env_file` of `svc` as it is now, for whoever is about to read it.
pub(crate) fn before(svc: &Service) -> Option<Before> {
    let Kind::Process(spec) = &svc.kind else {
        return None;
    };
    spec.env_file.as_deref().map(Before::of)
}

/// Whether two changes came as long after their starts: the files are looked at every few seconds, and no program takes
/// exactly the same time twice.
fn are_alike(a: Duration, b: Duration) -> bool {
    a.abs_diff(b) <= Duration::from_secs(4) + a.max(b) / 10
}

/// The `env_file` of `svc`, unless `watch` looks at it already: then every save of it counts.
pub(crate) fn beside_watch(watched: &[Set], svc: &Service) -> Option<PathBuf> {
    let Kind::Process(spec) = &svc.kind else {
        return None;
    };
    let file = spec.env_file.as_ref()?;
    let in_set = |s: &Set| {
        let rel = file.strip_prefix(&s.dir).ok()?;
        let rel = rel
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/");
        let mut globs = s.globs.iter().map(|g| g.strip_prefix("./").unwrap_or(g));
        Some(globs.any(|g| crate::tasks::inputs::matches(g, &rel)))
    };
    let looked_at = watched.iter().any(|s| in_set(s) == Some(true));
    (!looked_at).then(|| file.clone())
}

/// The look at `file` alone.
pub(crate) fn set(file: &Path) -> Option<Set> {
    let mut glob = String::new();
    for c in file.file_name()?.to_str()?.chars() {
        // A class of the one character: a backslash would be a separator on Windows.
        match c {
            '*' | '?' | '[' => glob.extend(['[', c, ']']),
            c => glob.push(c),
        }
    }
    Some(Set {
        dir: file.parent()?.to_path_buf(),
        globs: vec![glob],
    })
}

/// What the save of `file`, the `env_file` of `svc`, comes to.
pub(crate) fn next(e: &Engine, svc: &Service, file: &Path) -> Next {
    let Kind::Process(spec) = &svc.kind else {
        return Next::Nothing;
    };
    // Never a pipe: reading it would take from the program what somebody writes for it.
    let Ok(text) = doze_os::fs::read_regular(file) else {
        return Next::Nothing;
    };
    let now = spec.gets_of(doze_os::dotenv::parse(&text));
    let name = &svc.name;
    let run = e.run_of(name);
    let saved = std::fs::metadata(file).and_then(|m| m.modified()).ok();
    let (names, next) = e.update(|c| {
        let given = &mut c.live.entry(name.clone()).or_default().env_file;
        let differ = given.differing(&now);
        let names = doze_os::dotenv::said(differ, &text);
        if names.is_empty() && given.vars.is_some() {
            given.leave();
            (given.seen, given.left_out) = (None, false);
            return (names, Next::Nothing);
        }
        if run.is_none() && given.is_a_persons(saved) {
            given.forgive();
        }
        (names, given.next(Instant::now(), now))
    });
    let shown = file.display();
    let older = match next {
        Next::Restart => {
            tracing::info!("\"{name}\": {shown} has other variables now ({names})");
            return next;
        }
        Next::Nothing if names.is_empty() => None,
        Next::Wait(quiet, _) => Some(format!(
            "runs with older variables: its env_file changed after each of its last starts, and it is restarted once that is left alone for {} (doze restart {name} does it now)",
            crate::spoken::duration(quiet)
        )),
        Next::Nothing => {
            tracing::warn!(
                "\"{name}\" is not restarted again: {shown} changes after each start ({names})"
            );
            Some(format!(
                "runs with older variables: its env_file changes after each of its starts (doze restart {name})"
            ))
        }
    };
    let Some(run) = run else {
        // Nothing runs that could have a condition: what went wrong with it says it too.
        let failed = older.map(|_| match next {
            Next::Wait(quiet, _) => format!(
                "{BESIDES} changed during its last starts; the next try is once that is left alone for {}",
                crate::spoken::duration(quiet)
            ),
            _ => format!(
                "{BESIDES} changes during each of its starts, and it is not started for that again"
            ),
        });
        e.update(|c| c.m.failed_besides(name, BESIDES, failed.as_deref()));
        return next;
    };
    let said = older.map(|title| Condition {
        id: "behind_env_file".into(),
        level: Some(Level::Warn),
        title,
        detail: format!("{shown}: {names}"),
        fix: None,
        doc: None,
    });
    let fx = e.update(|c| {
        c.m.report(name, run, "env_file", said.into_iter().collect())
    });
    e.run(fx);
    next
}

#[cfg(test)]
#[path = "env_file_tests.rs"]
mod tests;
