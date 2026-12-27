//! Whether a folder that somebody named as the doze home (`DOZE_HOME`) is one, told by what doze writes and never by a
//! name alone: `projects`, `reports` or `bin` are everyday names. Something in it must show that doze made it. Otherwise
//! all of it stays. What of it is doze's then is `layout.rs`'s to say, as for the person's own.

use super::files::names_in;
use doze_names::ca_roots::Roots;
use std::path::Path;

/// The registry of names.
pub(super) const REGISTRY: &str = "names.json";
/// Before the name of a project's folder that is being removed.
pub(super) const GOING: &str = ".going-";

/// A run that was stopped may have taken the marks before the rest.
pub(crate) const UNMARKED: &str =
    "nothing in it shows that doze made it, or an uninstall that was stopped took that away";

/// Why all of `home` stays; `None` when what is doze's in it is doze's to remove. `shown` is whether that doze made it is
/// known: it is the person's own, or was seen before in this run, for the steps before the files take some marks away.
pub(crate) fn doubt(home: &Path, shown: bool) -> Option<String> {
    if let Err(e) = std::fs::read_dir(home)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Some(format!("it cannot be looked into: {e}"));
    }
    if let Err(e) = doze_os::fs::disks_in(home) {
        return Some(format!("which disks are mounted in it cannot be told: {e}"));
    }
    if !shown && !names_in(home).is_empty() && !marked(home) {
        return Some(UNMARKED.to_owned());
    }
    None
}

/// Whether doze itself wrote something in `home`: a project's record, the registry of names, the engine's record, a
/// certificate authority or a backup; or a removal of doze's was stopped halfway through a project. Each is read, not
/// taken by its name.
fn marked(home: &Path) -> bool {
    let json = |at: &Path| -> Option<serde_json::Value> {
        serde_json::from_slice(&std::fs::read(at).ok()?).ok()
    };
    let record = |dir: &Path| {
        let read = doze_projects::load(dir).ok().flatten();
        read.is_some_and(|p| p.schema > 0 && !p.config.is_empty()) || is_going(dir)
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
        || !super::backups::look(home).is_empty()
}

/// Whether `dir` has the name that a removal gives a project's folder, and the lock of its daemon.
fn is_going(dir: &Path) -> bool {
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    name.starts_with(GOING) && super::in_project::lock(dir).is_file()
}

#[cfg(test)]
#[path = "ours_tests.rs"]
mod tests;
