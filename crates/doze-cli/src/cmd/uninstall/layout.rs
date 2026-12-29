//! What doze writes in its home, file by file: each is told by where it is and by what is in it. A name alone says
//! nothing, for `bin`, `reports` or `homes` are words a person uses too. What is not shown to be doze's stays.

use super::ours::GOING;
use doze_containers_cli::leaving as engine;
use doze_fetch::registry::seen;
use doze_names::ca_files;
use doze_os::fs::{Sorted, Whose};
use doze_projects::{at_login, settings};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The folders doze makes in its home, beside the authority's.
const FOLDERS: [&str; 16] = [
    "backups",
    "bin",
    "cache",
    "containers",
    "desk",
    "downloads",
    "held",
    "locks",
    "modules",
    "names-users",
    "projects",
    "registry",
    "reports",
    "resets",
    "restores",
    "shared",
];
/// The programs an older doze put in `bin`.
const PROGRAMS: [&str; 4] = ["doze", "dzc", "doze-aws", "doze-kafka"];

/// What of `at`, an entry of the home `home`, is doze's and what is not. Nothing is changed.
pub(super) fn sort(home: &Path, at: &Path) -> Sorted {
    doze_os::fs::sort(at, &|at| whose(home, at))
}

/// Removes what is doze's of `at`: each file is judged once more right before it goes.
///
/// A download's files are told by when they last changed, and one that goes changes the others it is a hard link of. So
/// they are judged before the first goes. A download that is all doze's gets a name first that says so, for a run that is
/// killed among them is finished by the next. In one with something of somebody else's in it, a file that was doze's then is
/// so while its text is as it was.
pub(super) fn remove(home: &Path, at: &Path) -> Sorted {
    renamed(home, at);
    let before = before(home, at);
    doze_os::fs::remove(at, &judge(home, &before))
}

/// Gives each download in `at` that is all doze's the name that says so.
fn renamed(home: &Path, at: &Path) {
    for one in super::files::names_in(at)
        .iter()
        .filter(|_| unpacks(home, at))
    {
        let name = one.file_name().unwrap_or_default().to_string_lossy();
        if is_key(&name) && one.is_dir() && sort(home, one).theirs.is_empty() {
            let _ = std::fs::rename(one, at.join(format!("{GOING}{name}")));
        }
    }
}

type Written = Option<(SystemTime, u64)>;

/// The files of the downloads in `at` that are doze's now, each as it is written.
fn before(home: &Path, at: &Path) -> Vec<(Written, PathBuf)> {
    if !unpacks(home, at) {
        return Vec::new();
    }
    let ours = sort(home, at).doze.into_iter();
    ours.map(|p| (as_written(&p), p)).collect()
}

fn unpacks(home: &Path, at: &Path) -> bool {
    ["downloads", "cache"].iter().any(|d| at == home.join(d))
}

/// Whether `at` was doze's then, and its text is as it was.
fn as_before(before: &[(Written, PathBuf)], at: &Path) -> bool {
    let was = before.iter().find(|(_, p)| p == at);
    was.is_some_and(|(was, _)| was.is_some() && *was == as_written(at))
}

fn judge(home: &Path, before: &[(Written, PathBuf)]) -> impl Fn(&Path) -> Whose {
    move |at| match whose(home, at) {
        Whose::Theirs if as_before(before, at) => Whose::Doze,
        said => said,
    }
}

/// What changes when somebody writes to the file, and not when a link to it goes.
fn as_written(at: &Path) -> Written {
    let meta = std::fs::symlink_metadata(at).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Whose `at` is, which is in the home `home`.
fn whose(home: &Path, at: &Path) -> Whose {
    let Ok(rel) = at.strip_prefix(home) else {
        return Whose::Theirs;
    };
    let rel: Vec<String> = rel
        .iter()
        .map(|part| part.to_string_lossy().into_owned())
        .collect();
    let rel: Vec<&str> = rel.iter().map(String::as_str).collect();
    let is_dir = at.is_dir();
    let doze = match rel.as_slice() {
        ["ca", ..] => return ca_files::whose(&home.join("ca"), at),
        ["containers", "engine", ..] => return engine::whose(home, at),
        ["containers", "logs", ..] => return engine::whose_log(&home.join("containers/logs"), at),
        // A link that somebody made to where their backups are is the only word of them.
        ["backups"] | ["backups", _] if super::files::is_link(at) => false,
        // What was shown to be doze's, all of it, before it got this name.
        ["downloads" | "cache", going, ..] if going.strip_prefix(GOING).is_some_and(is_key) => {
            return if is_dir { folder(at) } else { Whose::Doze };
        }
        // A link that stands for one of the folders goes as a link: what it leads to is not looked through.
        [top] if FOLDERS.contains(top) && is_dir => return folder(at),
        [top] => at.is_file() && is_record(at, top),
        [top, inner @ ..] => match (*top, is_dir) {
            (_, true) if is_folder(top, inner) => return folder(at),
            (_, true) => false,
            ("modules", _) => is_of_a_build(at, inner),
            ("downloads" | "cache", _) => is_unpacked(&home.join(top), at, inner),
            _ => is_inner(at, top, inner),
        },
        [] => false,
    };
    if doze { Whose::Doze } else { Whose::Theirs }
}

fn folder(at: &Path) -> Whose {
    match std::fs::symlink_metadata(at) {
        Ok(m) if m.is_symlink() => Whose::Doze,
        _ => Whose::Folder,
    }
}

/// Whether doze makes a folder at `inner` in its folder `top`.
fn is_folder(top: &str, inner: &[&str]) -> bool {
    match (top, inner) {
        // `<namespace>/<module>`, a copy of the registry.
        ("registry", [_] | [_, _])
        | ("backups", [_])
        | ("modules", [_] | [_, _])
        | ("containers", ["run" | "data"]) => true,
        ("modules", [_, _, build] | [_, _, build, "bin"]) => is_build(build),
        // An address that was fetched, unpacked. What is in it is told by when it came.
        ("downloads" | "cache", [key, ..]) => is_key(key),
        _ => false,
    }
}

/// A file right in the home. One that is empty and has such a name is nobody's loss.
fn is_record(at: &Path, name: &str) -> bool {
    if half_written(name).is_some() {
        return is_one_of(name, &RECORDS);
    }
    if name.ends_with(".lock") {
        return RECORDS.contains(&name.trim_end_matches(".lock")) && is_empty(at);
    }
    if !RECORDS.contains(&name) {
        return false;
    }
    let Some(text) = text(at) else {
        return false;
    };
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    match name {
        _ if is_empty(at) => true,
        "netd.pid" => number(text.trim()),
        // Its pid, when, and the address it answers at.
        "netd.resolver" => {
            let parts: Vec<&str> = text.split_whitespace().collect();
            matches!(parts.as_slice(), [pid, when, addr]
                if number(pid) && number(when) && addr.parse::<std::net::SocketAddr>().is_ok())
        }
        "homes" => text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .all(|l| Path::new(l.trim()).is_absolute()),
        seen::FILE => {
            let mut lines = text.lines().filter(|l| !l.starts_with('#'));
            lines.all(|l| !seen::parse(l).is_empty())
        }
        "routes.json" => doze_names::routes::is_record(at),
        "fixed.json" => {
            serde_json::from_slice::<Vec<doze_names::fixed::Fixed>>(text.as_bytes()).is_ok()
        }
        _ => object(at).is_some_and(|all| is_table(name, &all)),
    }
}

/// The files doze keeps right in its home.
const RECORDS: [&str; 14] = [
    "names.json",
    "names.ports.json",
    "routes.json",
    "domains.json",
    "loopback.json",
    "aws-ingress.json",
    "fixed.json",
    "update.json",
    settings::FILE,
    at_login::FILE,
    "netd.pid",
    "netd.resolver",
    "homes",
    seen::FILE,
];

/// Whether `all` is what doze keeps in its file `name`.
fn is_table(name: &str, all: &Map<String, Value>) -> bool {
    let each = |keys: &[&str], one: &str| {
        all.values().all(|v| {
            v.as_object()
                .is_some_and(|o| o.contains_key(one) && only(o, keys))
        })
    };
    match name {
        // A newer doze's names it by its format.
        "names.json" => {
            all.get("_format").is_some_and(|f| f["format"].is_u64())
                || all
                    .values()
                    .all(|v| v["ip"].is_string() && v["pid"].is_i64())
        }
        "names.ports.json" => each(&["pid", "ip", "ports"], "pid"),
        "aws-ingress.json" => each(&["target", "pid"], "target"),
        "update.json" => only(
            all,
            &["checked_at", "attempted_at", "latest", "shown_at", "failed"],
        ),
        settings::FILE => only(all, &settings::ALL),
        at_login::FILE => only(all, &at_login::ALL),
        // An older doze's, which left them empty.
        _ => all.is_empty(),
    }
}

/// A file in one of the folders.
fn is_inner(at: &Path, top: &str, inner: &[&str]) -> bool {
    let link = std::fs::symlink_metadata(at).is_ok_and(|m| m.is_symlink());
    match (top, inner) {
        ("bin", [name]) => {
            PROGRAMS.contains(&name.trim_end_matches(".exe"))
                && (link || is_empty(at) || is_program(at))
        }
        ("reports", [name]) => {
            let when = name
                .strip_prefix("doze-bug-")
                .and_then(|n| n.strip_suffix(".md"));
            // One that somebody added to since is theirs: doze asks for that.
            let written = std::fs::metadata(at).and_then(|m| m.modified()).ok();
            let when = when.and_then(|n| crate::cmd::bug::at(n.parse().ok()?));
            when.is_some_and(|when| is_empty(at) || written == Some(when))
        }
        ("backups", [_, name]) => {
            *name == "restoring.lock" && is_empty(at) || doze_backup::shelf::is_left(at)
        }
        // One that is not placed stops the uninstall, long before this.
        ("restores", [name]) => doze_backup::note::is_over(at, name),
        ("locks", [name]) if doze_os::copying::LOCKS.contains(name) => is_empty(at),
        ("locks", ["registry-seen.lock"]) => is_empty(at),
        ("locks", [name]) => {
            let key = name
                .strip_prefix("lock-")
                .and_then(|n| n.strip_suffix(".lock"));
            key.is_some_and(is_key) && is_empty(at)
        }
        ("registry", [_, _, name]) => is_registry(at, name),
        ("resets", [name]) => is_note(
            at,
            name,
            &[
                "project",
                "block",
                "folders",
                "containers",
                "volumes",
                "stacks",
                "empty",
            ],
        ),
        ("held", [name]) => is_note(at, name, &["project"]),
        ("shared", [name]) => *name == "names-off" && is_empty(at),
        ("desk", [name]) => match *name {
            "app.lock" => is_empty(at),
            "app.log" => at.is_file(),
            "app.sock" => !at.is_file(),
            "prefs.json" => is_empty(at) || object(at).is_some(),
            _ => half_written(name).is_some_and(|of| stem(of) == "prefs"),
        },
        // A name's owner, and in its file the path of the program.
        ("names-users", [_]) => text(at).is_some_and(|text| {
            text.trim().lines().count() == 1 && Path::new(text.trim()).is_absolute()
        }),
        ("containers", ["default-socket.json"]) => {
            is_note(at, "default-socket.json", &["socket", "was", "ours"])
        }
        ("containers", ["run", name]) => {
            let own = [
                "console.log",
                "daemon.lock",
                "vm-size.json",
                "vmm.lock",
                "vmm.log",
            ];
            // A socket holds nothing.
            link || !at.is_file() || own.contains(name)
        }
        _ => false,
    }
}

/// A note of doze's in a file of its own: an object with `keys` and no others.
fn is_note(at: &Path, name: &str, keys: &[&str]) -> bool {
    let named = name.ends_with(".json") || name.ends_with(".json.new") || name.ends_with(".lock");
    named && (is_empty(at) || object(at).is_some_and(|all| only(&all, keys)))
}

fn is_registry(at: &Path, name: &str) -> bool {
    use doze_fetch::registry::{index, meta};
    let reads = |ok: fn(&str) -> bool| is_empty(at) || text(at).is_some_and(|t| ok(&t));
    match name {
        "index.yaml" => reads(|t| index::parse(t).is_ok()),
        "meta.yaml" => reads(|t| meta::parse(t).is_ok()),
        _ => half_written(name).is_some_and(|of| ["index", "meta"].contains(&of)),
    }
}

/// A file of a module's build, or the lock beside it: the marks doze leaves in one, and the module's one program.
fn is_of_a_build(at: &Path, inner: &[&str]) -> bool {
    match inner {
        [_, _, lock] => lock.strip_suffix(".lock").is_some_and(is_build) && is_empty(at),
        [_, _, build, mark] if is_build(build) => [
            doze_fetch::archive::SHA_FILE,
            doze_fetch::modules::PROTOCOL_FILE,
        ]
        .contains(mark),
        [_, module, build, "bin", program] if is_build(build) => {
            let program = program.trim_end_matches(".exe");
            program == format!("doze-{module}") || program == format!("{module}-plugin")
        }
        _ => false,
    }
}

/// A file of an address that was fetched and unpacked at `top`: the lock beside it, or what came with it. Doze writes the
/// checksum once all of it is there, so a file that changed later is somebody else's.
fn is_unpacked(top: &Path, at: &Path, inner: &[&str]) -> bool {
    let key = match inner {
        [lock] => return lock.strip_suffix(".lock").is_some_and(is_key) && is_empty(at),
        [key, ..] if is_key(key) => key,
        _ => return false,
    };
    let content = top.join(key);
    let marked = doze_fetch::archive::recorded_sha(&content).is_some_and(|sha| {
        let hex = sha.strip_prefix("sha256:").unwrap_or(&sha);
        hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())
    });
    let mark = changed(&content.join(doze_fetch::archive::SHA_FILE));
    marked && changed(at).is_some_and(|when| mark.is_some_and(|mark| when <= mark))
}

/// When the file `at` itself last changed or came where it is.
fn changed(at: &Path) -> Option<SystemTime> {
    let meta = std::fs::symlink_metadata(at).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let (s, ns) = (meta.ctime(), meta.ctime_nsec());
        let since = std::time::Duration::new(u64::try_from(s).ok()?, u32::try_from(ns).ok()?);
        SystemTime::UNIX_EPOCH.checked_add(since)
    }
    // Windows does not say when a file was moved.
    #[cfg(not(unix))]
    {
        let (made, written) = (meta.created().ok()?, meta.modified().ok()?);
        Some(made.max(written))
    }
}

/// Whether `at`, in the projects' folder, is a project's: doze's record of it, what its daemon leaves in `run`, or a name
/// that only a removal gives.
pub(super) fn is_project(at: &Path) -> bool {
    let name = at.file_name().unwrap_or_default().to_string_lossy();
    let recorded = doze_projects::load(at).ok().flatten();
    let run = at.join("run");
    let daemon = ["doze.pid", "doze.daemon.lock", "doze.ctl.lock"];
    name.starts_with(GOING)
        || doze_projects::deleted::is_remnant(at) && at.is_dir()
        || doze_projects::half_way::is_plan(at)
        || recorded.is_some_and(|p| p.schema > 0)
        || object(&at.join("shares.json")).is_some_and(|all| is_shares(&all))
        || daemon.iter().any(|f| run.join(f).is_file())
}

/// Whether `all` is what the daemon of the shared containers keeps of them.
fn is_shares(all: &Map<String, Value>) -> bool {
    let one = |v: &Value| v["settings"].is_object() && v["projects"].is_array();
    !all.is_empty() && all.values().all(one)
}

/// Whether `name` is one of `records`, or one of them half written.
pub(super) fn is_one_of(name: &str, records: &[&str]) -> bool {
    let half = half_written(name);
    let of = |r: &&str| *r == name || half.is_some_and(|of| *r == of || stem(r) == of);
    records.iter().any(of)
}

/// What a half-written file was to become: doze writes one whole beside its place first (`names.json.tmp`,
/// `update.json.tmp4711`, `routes.tmp.4711.1795311937`), and one that was stopped there leaves it.
fn half_written(name: &str) -> Option<&str> {
    ca_files::half_written(name).or_else(|| {
        let (of, pid) = name.rsplit_once(".tmp")?;
        (!of.is_empty() && pid.bytes().all(|b| b.is_ascii_digit())).then_some(of)
    })
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// A name made of the first half of a checksum.
fn is_key(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `<version>-<system>`, a module's build, whole or on its way.
fn is_build(name: &str) -> bool {
    let systems = ["-apple-darwin", "-pc-windows-msvc", "-unknown-"];
    name.starts_with(|c: char| c.is_ascii_digit()) && systems.iter().any(|s| name.contains(s))
}

fn is_empty(at: &Path) -> bool {
    std::fs::metadata(at).is_ok_and(|m| m.is_file() && m.len() == 0)
}

/// Whether the file is a program of this or another system.
fn is_program(at: &Path) -> bool {
    use std::io::Read as _;
    let mut head = [0; 4];
    let read = std::fs::File::open(at).and_then(|mut f| f.read_exact(&mut head));
    let magic = |m: &[u8]| head.starts_with(m);
    read.is_ok()
        && (magic(b"\x7fELF")
            || magic(b"MZ")
            || magic(&[0xcf, 0xfa, 0xed, 0xfe])
            || magic(&[0xca, 0xfe, 0xba, 0xbe]))
}

/// The file's text; what is not text, or longer than any record, has none.
fn text(at: &Path) -> Option<String> {
    const MOST: u64 = 16 << 20;
    let small = std::fs::metadata(at).is_ok_and(|m| m.len() <= MOST);
    small.then(|| std::fs::read_to_string(at).ok()).flatten()
}

fn object(at: &Path) -> Option<Map<String, Value>> {
    serde_json::from_slice(text(at)?.as_bytes()).ok()
}

fn only(all: &Map<String, Value>, keys: &[&str]) -> bool {
    all.keys().all(|k| keys.contains(&k.as_str()))
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
