//! Whether a folder that somebody named as the doze home (`DOZE_HOME`) is one, told by what doze writes and never by a
//! name alone: `projects`, `reports` or `bin` are everyday names. Something in it must show that doze made it, and nothing
//! in it may be of another's making. Otherwise all of it stays.

use super::files::names_in;
use super::layout;
use doze_names::ca_roots::Roots;
use std::path::Path;

/// The registry of names.
pub(super) const REGISTRY: &str = "names.json";
/// Before the name of a project's folder that is being removed.
pub(super) const GOING: &str = ".going-";

/// Why the files in `home` stay; `None` when they are doze's to remove. `shown` is whether it was seen before in this run
/// that doze made it: the steps before the files take some of the marks away.
pub(crate) fn doubt(home: &Path, shown: bool) -> Option<String> {
    let all = names_in(home);
    let odd = all.iter().find(|at| !layout::fits(at));
    if let Some(at) = odd {
        let name = at.file_name().unwrap_or_default().to_string_lossy();
        return Some(format!("{name} in it is not doze's"));
    }
    if !shown && !all.is_empty() && !marked(home) {
        return Some("nothing in it shows that doze made it".to_owned());
    }
    None
}

/// Whether doze itself wrote something in `home`: a project's record, the registry of names, the engine's record or a
/// certificate authority. Each is read, not taken by its name.
fn marked(home: &Path) -> bool {
    let json = |at: &Path| -> Option<serde_json::Value> {
        serde_json::from_slice(&std::fs::read(at).ok()?).ok()
    };
    let record = |dir: &Path| {
        let read = doze_projects::load(dir).ok().flatten();
        read.is_some_and(|p| p.schema > 0 && !p.config.is_empty())
    };
    let registry = json(&home.join(REGISTRY));
    let engine = json(&home.join("containers").join("engine").join("state.json"));
    names_in(&home.join("projects")).iter().any(|p| record(p))
        || registry.is_some_and(|v| v.pointer("/_format/format").is_some())
        || engine.is_some_and(|v| {
            ["in_use", "doors", "uninstalled"]
                .iter()
                .any(|k| v.get(k).is_some())
        })
        || Roots::of(home).current.is_some()
}

#[cfg(test)]
#[path = "ours_tests.rs"]
mod tests;
