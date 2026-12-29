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
//! A program may write its own `env_file` when it starts. That is told from a person's save by when it comes ([`Given::next`]).

use crate::engine::Engine;
use crate::stack::{Kind, Service};
use crate::watch::Set;
use doze_module_proto::msg::health::{Condition, Level};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A change this soon after a start was over, or while it went on, may be the program's own.
const SOON: Duration = Duration::from_secs(30);

/// How many changes in a row that come that soon are followed at once. A program that writes another value into its own
/// `env_file` at each start (the address of a tunnel) would be started again for ever.
const FOLLOWED: usize = 3;

/// How long the file has to be left alone before the ones after that are followed, each in its turn; then none is. A person
/// who saves often gets the last one so, and a program that writes at each start stays up in the end.
const QUIET: [Duration; 2] = [Duration::from_secs(10), Duration::from_secs(60)];

/// What the latest start of an instance got of its `env_file`, and how the changes since came.
#[derive(Default)]
pub(crate) struct Given {
    /// `None`: the start did not come so far.
    vars: Option<BTreeMap<String, String>>,
    /// When that start was over; `None`: it goes on.
    over: Option<Instant>,
    /// How many changes in a row were followed at once, each [`SOON`].
    followed: usize,
    /// How many of those after them were, once the file was left alone.
    waited: usize,
    /// Which wait is the latest: another change, or a start, ends the one before.
    turn: u64,
    /// The latest wait is over.
    due: bool,
}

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
    /// A start begins.
    pub(crate) fn starts(&mut self) {
        (self.vars, self.over) = (None, None);
        self.leave();
    }

    /// The program is started with these.
    pub(crate) fn given(&mut self, vars: BTreeMap<String, String>) {
        self.vars = Some(vars);
    }

    /// The start is over, however it went.
    pub(crate) fn is_over(&mut self, now: Instant) {
        self.over = Some(now);
    }

    /// A person stops it, or starts it again: what came before says nothing of what comes.
    pub(crate) fn forgive(&mut self) {
        (self.followed, self.waited) = (0, 0);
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

    /// Those whose value is another in `now`, or that are in one of the two only: each with the value it has there. One that
    /// is gone has none: what it was may be a secret whole ([`may_be_said`](doze_os::dotenv::may_be_said)).
    fn differing<'a>(&'a self, now: &'a BTreeMap<String, String>) -> Vec<(&'a str, &'a str)> {
        static NONE: BTreeMap<String, String> = BTreeMap::new();
        let then = self.vars.as_ref().unwrap_or(&NONE);
        let gone = then.keys().filter(|name| !now.contains_key(*name));
        let other = now.iter().filter(|(name, v)| then.get(*name) != Some(v));
        other
            .map(|(name, v)| (name.as_str(), v.as_str()))
            .chain(gone.map(|name| (name.as_str(), "")))
            .collect()
    }

    /// What a change that is there `now` comes to.
    fn next(&mut self, now: Instant) -> Next {
        if std::mem::take(&mut self.due) {
            self.waited += 1;
            return Next::Restart;
        }
        let soon = |over: Instant| now.saturating_duration_since(over) < SOON;
        if !self.over.is_none_or(soon) {
            self.forgive();
            return Next::Restart;
        }
        if self.followed < FOLLOWED {
            self.followed += 1;
            return Next::Restart;
        }
        self.leave();
        match QUIET.get(self.waited) {
            Some(quiet) => Next::Wait(*quiet, self.turn),
            None => Next::Nothing,
        }
    }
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
    let (names, next) = e.update(|c| {
        let given = &mut c.live.entry(name.clone()).or_default().env_file;
        let differ = given.differing(&now);
        let names = doze_os::dotenv::said(differ, &text);
        if names.is_empty() && given.vars.is_some() {
            given.leave();
            return (names, Next::Nothing);
        }
        (names, given.next(Instant::now()))
    });
    let shown = file.display();
    let older = match next {
        Next::Restart => {
            tracing::info!("\"{name}\": {shown} has other variables now ({names})");
            return next;
        }
        Next::Nothing if names.is_empty() => None,
        Next::Wait(..) => Some(
            "runs with older variables: its env_file changed after each of its last starts, and it is restarted when that stops".to_owned(),
        ),
        Next::Nothing => {
            tracing::warn!(
                "\"{name}\" is not restarted again: {shown} changes each time it starts ({names})"
            );
            Some(format!(
                "runs with older variables: its env_file changes each time it starts (doze restart {name})"
            ))
        }
    };
    let said = older.map(|title| Condition {
        id: "behind_env_file".into(),
        level: Some(Level::Warn),
        title,
        detail: format!("{shown}: {names}"),
        fix: None,
        doc: None,
    });
    if let Some(run) = run {
        let fx = e.update(|c| {
            c.m.report(name, run, "env_file", said.into_iter().collect())
        });
        e.run(fx);
    }
    next
}

#[cfg(test)]
#[path = "env_file_tests.rs"]
mod tests;
