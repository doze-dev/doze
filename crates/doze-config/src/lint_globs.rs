//! Patterns that match no file: an app's or a service's `watch`, a task's `inputs`. A misspelt one says nothing by itself:
//! no save restarts the app, and the task never runs again. For `doze lint` alone, as a pattern may have a large folder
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
        for p in patterns.iter().filter(|p| finds_nothing(c, p, &made)) {
            let said = format!(
                "{place}: {}: {what} {p:?} matches no file in {}, so {so}",
                i.title(),
                c.dir
            );
            out.push(i.shown.owned(said));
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
    let from = crate::paths::clean(&dir.join(inputs::root(pattern).trim_start_matches('/')));
    let comes = |m: &PathBuf| m.starts_with(&from) || from.starts_with(m);
    !made.iter().any(comes) && inputs::files(dir, &[pattern.to_owned()]).is_empty()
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
