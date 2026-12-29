//! The `env_file` of an app or a service: what its program got of it, and whether a save of it counts.
//!
//! A program reads its variables when it is started, so one that runs goes on with the old ones after an edit. A save counts
//! when it gives the program a variable that it does not have, takes one away, or changes one: not a comment, not a file
//! that is written again as it was, and not a variable that the block's `env` sets anyway. A file that is gone, or cannot be
//! read, says nothing: an editor may be about to write it.
//!
//! The values are secrets: they are compared here, and no text says one.

use crate::engine::Engine;
use crate::stack::{Kind, Service};
use crate::watch::Set;
use doze_module_proto::msg::health::{Condition, Level};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A save this soon after the start may be the program's own.
const SOON: Duration = Duration::from_secs(10);

/// How many times in a row a save that soon is followed. A program that writes another value into its own `env_file` at each
/// start (the address of a tunnel) would be started again for ever.
const FOLLOWED: usize = 3;

/// What the latest start of an instance got of its `env_file`.
#[derive(Default)]
pub(crate) struct Given {
    /// `None`: the start did not come so far.
    vars: Option<BTreeMap<String, String>>,
    at: Option<Instant>,
    /// How many saves in a row came [`SOON`] after a start.
    soon: usize,
}

impl std::fmt::Debug for Given {
    /// Without the values.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names = self.vars.as_ref().map(|v| v.keys().collect::<Vec<_>>());
        f.debug_struct("Given")
            .field("vars", &names)
            .field("soon", &self.soon)
            .finish_non_exhaustive()
    }
}

impl Given {
    /// A start begins.
    pub(crate) fn starts(&mut self) {
        self.vars = None;
    }

    /// The program is started with these.
    pub(crate) fn given(&mut self, vars: BTreeMap<String, String>) {
        self.vars = Some(vars);
        self.at = Some(Instant::now());
    }

    /// The names whose value is another in `now`, or that are in one of the two only.
    fn differing(&self, now: &BTreeMap<String, String>) -> Vec<String> {
        let Some(then) = &self.vars else {
            return now.keys().cloned().collect();
        };
        let gone = then.keys().filter(|name| !now.contains_key(*name));
        let other = now.iter().filter(|(name, v)| then.get(*name) != Some(v));
        other.map(|(name, _)| name).chain(gone).cloned().collect()
    }

    /// Whether a save now is one too many ([`FOLLOWED`]).
    fn too_many(&mut self) -> bool {
        let soon = self.at.is_some_and(|at| at.elapsed() < SOON);
        self.soon = if soon { self.soon + 1 } else { 0 };
        self.soon > FOLLOWED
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

/// Whether the save of `file`, the `env_file` of `svc`, has to start its program again.
pub(crate) fn counts(e: &Engine, svc: &Service, file: &Path) -> bool {
    let Kind::Process(spec) = &svc.kind else {
        return false;
    };
    let Ok(now) = spec.env_file_vars() else {
        return false;
    };
    let name = &svc.name;
    let run = e.run_of(name);
    let (names, too_many, never) = e.update(|c| {
        let given = &mut c.live.entry(name.clone()).or_default().env_file;
        let names = given.differing(&now);
        let too_many = run.is_some() && !names.is_empty() && given.too_many();
        (names, too_many, given.vars.is_none())
    });
    if names.is_empty() && !never {
        return false;
    }
    let names = names.join(", ");
    let file = file.display();
    let Some(run) = run.filter(|_| too_many) else {
        tracing::info!("\"{name}\": {file} has other variables now ({names})");
        return true;
    };
    tracing::warn!(
        "\"{name}\" is not restarted again: {file} changes each time it starts ({names})"
    );
    let what = Condition {
        id: "behind_env_file".into(),
        level: Some(Level::Warn),
        title: format!(
            "runs with older variables: its env_file changed after each of the last {FOLLOWED} restarts (doze restart {name})"
        ),
        detail: format!("{file}: {names}"),
        fix: None,
        doc: None,
    };
    let fx = e.update(|c| c.m.report(name, run, "env_file", vec![what]));
    e.run(fx);
    false
}
