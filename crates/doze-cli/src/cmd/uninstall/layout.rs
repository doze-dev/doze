//! What doze writes in its home, and where: told of each entry by its name and by the first levels inside it, down to where
//! a folder of the person's own with the same name would differ. What does not fit, or cannot be looked at, is not doze's.

use super::files::{FINDER, known};
use super::ours::GOING;
use doze_names::ca_roots::Roots;
use std::path::Path;

/// Whether the entry `at` of a home has a name doze gives, and in it only what doze puts there.
pub(super) fn fits(at: &Path) -> bool {
    let name = name_of(at);
    let name = whole(&name);
    if !known(name) {
        return false;
    }
    match name {
        "projects" => each(at, &|p, name| name.starts_with(GOING) || is_project(p)),
        "reports" => each(at, &|_, name| name.starts_with("doze-bug-")),
        "downloads" => each(at, &|_, name| is_key(name)),
        "locks" => each(at, &|_, name| name.starts_with("lock-")),
        // `<namespace>/<module>/index.yaml`: a copy of the registry.
        "registry" => each(at, &|ns, _| {
            each(ns, &|module, _| {
                each(module, &|p, name| {
                    let doc = ["index", "meta"].contains(&stem(name));
                    p.is_file() && doc && (name.ends_with(".yaml") || is_temporary(name))
                })
            })
        }),
        // `<namespace>/<module>/<version>-<system>`, a build, and its lock beside it.
        "modules" => each(at, &|ns, _| {
            each(ns, &|module, _| each(module, &|p, name| is_build(p, name)))
        }),
        "resets" | "held" => each(at, &|p, name| {
            p.is_file() && [".json", ".lock"].iter().any(|x| whole(name).ends_with(x))
        }),
        "shared" => each(at, &|p, name| name == "names-off" && p.is_file()),
        "desk" => each(at, &|p, name| {
            let own = ["app.lock", "app.log", "app.sock", "prefs.json"];
            !p.is_dir() && own.contains(&whole(name))
        }),
        "containers" => each(at, &is_engines),
        // A name's owner, and in its file the path of the program.
        "names-users" => each(at, &|p, _| {
            std::fs::read_to_string(p).is_ok_and(|t| Path::new(t.trim()).is_absolute())
        }),
        "ca" => is_authority(at),
        // An older doze made these two.
        "bin" => each(at, &|p, name| {
            !p.is_dir() && (name == "doze" || name == "dzc" || name.starts_with("doze-"))
        }),
        "cache" => each(at, &|_, name| is_key(name)),
        _ => at.is_file(),
    }
}

fn name_of(at: &Path) -> String {
    at.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Whether `ok` holds for everything in the folder `dir`. One that cannot be read is nobody's to delete.
fn each(dir: &Path, ok: &dyn Fn(&Path, &str) -> bool) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut all| {
        all.all(|e| {
            e.is_ok_and(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                name == FINDER || ok(&e.path(), &name)
            })
        })
    })
}

/// The file that `name` is a half-written copy of (`names.json.tmp`, `update.json.tmp4711`), or `name`: doze writes a file
/// whole under such a name first, and one that was stopped there leaves it.
pub(super) fn whole(name: &str) -> &str {
    match name.rsplit_once(".tmp") {
        Some(("netd", "")) => "netd.resolver",
        Some((of, pid)) if of.contains('.') && pid.bytes().all(|b| b.is_ascii_digit()) => of,
        _ => name,
    }
}

fn is_temporary(name: &str) -> bool {
    let end = name.rsplit_once(".tmp").map(|(_, pid)| pid);
    end.is_some_and(|pid| pid.bytes().all(|b| b.is_ascii_digit()))
}

fn stem(name: &str) -> &str {
    name.split('.').next().unwrap_or_default()
}

/// A name made of the first half of a checksum: an address that was fetched, or its lock.
fn is_key(name: &str) -> bool {
    let key = stem(name);
    key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A module's build, unpacked or on its way, or the lock beside it.
fn is_build(at: &Path, name: &str) -> bool {
    let (build, lock) = match name.strip_suffix(".lock") {
        Some(build) => (build, true),
        None => (whole(name), false),
    };
    let systems = ["-apple-darwin", "-pc-windows-msvc", "-unknown-"];
    let named = build.starts_with(|c: char| c.is_ascii_digit())
        && systems.iter().any(|system| build.contains(system));
    named && if lock { at.is_file() } else { at.is_dir() }
}

/// A project's folder: doze's record of it, or what its daemon leaves in `run`.
fn is_project(at: &Path) -> bool {
    let recorded = doze_projects::load(at).ok().flatten();
    let run = at.join("run");
    let daemon = ["doze.pid", "doze.daemon.lock", "doze.ctl.lock"];
    recorded.is_some_and(|p| p.schema > 0) || daemon.iter().any(|f| run.join(f).is_file())
}

/// What the container engine keeps in the home.
fn is_engines(at: &Path, name: &str) -> bool {
    let plain = |name: &str| {
        ["sock", "lock", "log", "json"]
            .iter()
            .any(|x| name.rsplit_once('.').is_some_and(|(_, ext)| ext == *x))
    };
    match name {
        "data" => at.is_dir(),
        "engine" => each(at, &|p, name| match name {
            "state.json" | ".install.lock" | ".state.json.new" => p.is_file(),
            // A copy: `<version>-<commit>`.
            _ => {
                p.is_dir()
                    && name
                        .trim_start_matches('.')
                        .starts_with(|c: char| c.is_ascii_digit())
                    && name.contains('-')
            }
        }),
        "logs" => each(at, &|p, name| !p.is_dir() && name.starts_with("engine.log")),
        "run" => each(at, &|p, name| !p.is_dir() && plain(whole(name))),
        _ => whole(name) == "default-socket.json" && at.is_file(),
    }
}

/// A certificate authority: its root is told, or is beyond telling; or the history alone, which outlives it.
fn is_authority(at: &Path) -> bool {
    let r = Roots::of(at.parent().unwrap_or(at));
    r.current.is_some()
        || r.untold.is_some()
        || each(at, &|_, name| {
            name == doze_names::ca_history::HISTORY || name == "previous"
        })
}
