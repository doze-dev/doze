//! Patterns that match no file: an app's or a service's `watch`, a task's `inputs`. A misspelt one says nothing by itself:
//! no save restarts the app, and the task never runs again. So is a `watch` whose patterns with `!` leave out all that the others
//! match, and a pattern with `!` that can leave nothing out. For `doze lint` alone, as a pattern may have a large folder
//! walked, and a config is loaded by every command.
//!
//! Nothing is said where the file may come later: it is what a task makes that the block waits for (its `outputs`), or the
//! block's `dir` itself is not there, which `lint_paths` says.

use crate::model::{Command, Config, Instance};
use doze_engine::tasks::inputs;
use doze_order::Order;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// A warning for each pattern of an enabled block that matches nothing.
#[must_use]
pub fn warnings(cfg: &Config) -> Vec<String> {
    let mut out = Vec::new();
    for i in cfg.instances.iter().filter(|i| i.enabled) {
        let Some(c) = i.command() else {
            continue;
        };
        // A download with no `dir` runs where it lands.
        let lands = !c.download.is_empty() && !c.dir_set;
        if lands || !Path::new(&c.dir).is_dir() {
            continue;
        }
        let (what, patterns, so) = match c.task {
            true => ("inputs", &c.inputs, "a change there does not run it again"),
            false => ("watch", &c.watch, "a save there does not restart it"),
        };
        let made = made_before(cfg, i);
        let place = cfg.place(&i.name);
        let place = place.map_or_else(|| cfg.path.clone(), |at| at.to_string());
        let mut say = |what: String| {
            out.push(i.shown.owned(format!("{place}: {}: {what}", i.title())));
        };
        for p in patterns.iter().filter(|p| !c.task && is_no_pattern(p)) {
            say(format!(
                "watch {p:?} leaves nothing out: write a path or a pattern in {} straight after one \"!\"",
                c.dir
            ));
        }
        if !c.task && all_left_out(c, &made) {
            say(format!(
                "the patterns of watch together match no file in {}, so no save restarts it",
                c.dir
            ));
        }
        for p in patterns.iter().filter(|p| finds_nothing(c, p, &made)) {
            say(format!(
                "{what} {p:?} matches no file in {}, so {so}",
                c.dir
            ));
        }
    }
    out.order();
    out
}

fn finds_nothing(c: &Command, pattern: &str, made: &[PathBuf]) -> bool {
    // One that leaves files out is of use before there are any.
    if !c.task && pattern.starts_with('!') {
        return false;
    }
    let dir = Path::new(&c.dir);
    !comes_later(dir, pattern, made) && inputs::files(dir, &[pattern.to_owned()]).is_empty()
}

/// Whether a task makes what `pattern` matches.
fn comes_later(dir: &Path, pattern: &str, made: &[PathBuf]) -> bool {
    let from = crate::paths::clean(&dir.join(inputs::root(pattern).trim_start_matches('/')));
    let comes = |m: &PathBuf| m.starts_with(&from) || from.starts_with(m);
    made.iter().any(comes)
}

/// Whether `pattern` begins with `!` and can match nothing, whatever files come. One of a folder that is not there may be of
/// use later: a build makes `dist`.
fn is_no_pattern(pattern: &str) -> bool {
    let out = pattern.strip_prefix('!').map(|p| p.trim_end_matches('/'));
    out.is_some_and(|p| {
        p.is_empty() || p.starts_with(['!', '/', ' ', '\t']) || Path::new(p).is_absolute()
    })
}

/// Whether the patterns of `watch` that begin with `!` leave out all that the others match, or there are no others.
fn all_left_out(c: &Command, made: &[PathBuf]) -> bool {
    let dir = Path::new(&c.dir);
    let (out, by): (Vec<_>, Vec<_>) = c.watch.iter().cloned().partition(|p| p.starts_with('!'));
    if out.is_empty() || by.iter().any(|p| comes_later(dir, p, made)) {
        return false;
    }
    let set = doze_engine::watch::Set {
        dir: dir.to_path_buf(),
        globs: c.watch.clone(),
    };
    let found = inputs::files(dir, &by);
    // Where they match nothing by themselves, that is said of each.
    by.is_empty() || !found.is_empty() && !found.iter().any(|f| set.has(&dir.join(f)))
}

/// What the tasks make that `i` waits for, itself or through others.
fn made_before(cfg: &Config, i: &Instance) -> Vec<PathBuf> {
    let (mut out, mut seen) = (Vec::new(), BTreeSet::new());
    let mut todo = vec![i];
    while let Some(of) = todo.pop() {
        for need in of.deps.iter().filter_map(|d| cfg.instance(&d.name)) {
            if !seen.insert(&need.name) {
                continue;
            }
            if let Some(c) = need.command().filter(|c| c.task) {
                let dir = Path::new(&c.dir);
                out.extend(c.outputs.iter().map(|o| crate::paths::clean(&dir.join(o))));
            }
            todo.push(need);
        }
    }
    out
}
