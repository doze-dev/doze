//! Whether a folder that somebody named as the doze home (`DOZE_HOME`) is one, told by what doze writes and never by a
//! name alone: `projects`, `reports` or `bin` are everyday names. Something in it must show that doze made it, and nothing
//! in it may be of another's making. Otherwise all of it stays.

use super::files::{FINDER, known, names_in};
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
    let odd = all.iter().find(|at| !could_be_dozes(at));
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

/// Whether the entry `at` of a home has a name doze gives, and in it, as far as a look at its first level tells, only what
/// doze puts there. Doze makes no `bin` and no `cache` now; an older one did, in the person's own home.
fn could_be_dozes(at: &Path) -> bool {
    let name = at.file_name().unwrap_or_default().to_string_lossy();
    if !known(&name) || ["bin", "cache"].contains(&name.as_ref()) {
        return false;
    }
    let each = |ok: &dyn Fn(&Path, &str) -> bool| {
        names_in(at).iter().all(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name == FINDER || ok(p, &name)
        })
    };
    let ext = |p: &Path, all: &[&str]| p.extension().is_some_and(|x| all.iter().any(|a| x == *a));
    match name.as_ref() {
        "projects" => each(&|p, name| {
            name.starts_with(GOING) || p.join("project.json").is_file() || p.join("run").is_dir()
        }),
        "reports" => each(&|_, name| name.starts_with("doze-bug-")),
        "downloads" => each(&|_, name| {
            let key = name.split('.').next().unwrap_or_default();
            key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit())
        }),
        "locks" => each(&|_, name| name.starts_with("lock-")),
        "registry" => each(&|p, _| p.is_dir() || ext(p, &["json", "yaml"])),
        "modules" => each(&|p, _| p.is_dir()),
        "resets" | "held" => each(&|p, _| ext(p, &["json", "lock"])),
        "shared" => each(&|_, name| name == "names-off"),
        "containers" | "desk" | "names-users" => at.is_dir(),
        "ca" => {
            let r = Roots::of(at.parent().unwrap_or(at));
            r.current.is_some()
                || r.untold.is_some()
                || each(&|_, name| name == doze_names::ca_history::HISTORY || name == "previous")
        }
        _ => at.is_file(),
    }
}

#[cfg(test)]
#[path = "ours_tests.rs"]
mod tests;
