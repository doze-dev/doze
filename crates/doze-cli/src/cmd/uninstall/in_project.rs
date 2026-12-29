//! What is in a project's folder in the doze home: which of it is not doze's, and taking the rest away. Doze's own daemon
//! writes a few files right in it and in its `run`, each by a name of its own, and those are told one by one. All in
//! `clusters` and `logs` is the project's data and goes with it: a database's files have any name.

use super::files::{is_link, names_in, remove};
use super::layout;
use doze_daemon::ctl::RunDir;
use doze_projects::FILE_NAME;
use std::io;
use std::path::{Path, PathBuf};

/// The daemon's files in `run`, beside the ones of a process.
const RUN: [&str; 16] = [
    "blocks.json",
    "came-back",
    "doze.admin.sock",
    "doze.ctl.lock",
    "doze.daemon.lock",
    "doze.log",
    "doze.pid",
    "inputs.prints",
    "journal.jsonl",
    "journal.jsonl.1",
    "modules.pins",
    "places.json",
    "ports.given",
    "settings.prints",
    "shares-told.json",
    "told-no-volume.json",
];

/// What in the project's folder `dir` is not shown to be doze's, right in it and in its `run`.
pub(super) fn theirs_in(dir: &Path) -> Vec<PathBuf> {
    if is_link(dir) || !dir.is_dir() {
        return Vec::new();
    }
    let run = dir.join("run");
    let top = names_in(dir)
        .into_iter()
        .filter(|at| match name(at).as_str() {
            "clusters" | "logs" | "run" => !at.is_dir(),
            of => !(at.is_file() && layout::is_one_of(of, &[FILE_NAME, "shares.json"])),
        });
    // A link's own place is judged, and never what it leads to.
    let inside = Some(&run).filter(|run| !is_link(run)).into_iter();
    let inside = inside.flat_map(|run| names_in(run));
    top.chain(inside.filter(|at| !is_of_run(dir, at)))
        .filter(|at| !at.ends_with(doze_os::fs::FINDER))
        .collect()
}

fn name(at: &Path) -> String {
    at.file_name().unwrap_or_default().to_string_lossy().into()
}

/// Whether `at`, in the `run` of the project's folder `dir`, is the daemon's: a file by its name, and a folder by the block it
/// is named for.
fn is_of_run(dir: &Path, at: &Path) -> bool {
    let name = name(at);
    let of = |end: &str| {
        let block = name
            .strip_prefix("backend-")
            .and_then(|n| n.strip_suffix(end));
        block.is_some_and(|n| !n.is_empty())
    };
    if !at.is_dir() {
        // A socket, a pipe or a link holds nothing.
        return is_link(at) || !at.is_file() || of(".pid") || layout::is_one_of(&name, &RUN);
    }
    let started = std::fs::read_to_string(dir.join("run/blocks.json")).unwrap_or_default();
    let known = ["clusters", "logs"]
        .iter()
        .any(|d| dir.join(d).join(&name).exists());
    let holds_nothing = || names_in(at).iter().all(|p| !p.is_dir() && !p.is_file());
    of(".pids") || known || started.contains(&format!("\"{name}\"")) || holds_nothing()
}

/// The daemon's lock in the project's folder `dir`.
pub(super) fn lock(dir: &Path) -> PathBuf {
    RunDir::of(dir).path().join("doze.daemon.lock")
}

/// Removes the project's folder `dir` but `stays`, doze's record and the daemon's lock last: a run that is stopped here is
/// finished by the next, which knows the folder by them.
pub(super) fn take_apart(dir: &Path, stays: &[PathBuf]) -> Vec<(PathBuf, io::Error)> {
    let run = RunDir::of(dir).path().to_path_buf();
    let marks = [dir.join(FILE_NAME), lock(dir)];
    let its = |of: &Path| {
        let mut all = names_in(of);
        all.retain(|p| !stays.contains(p) && !marks.contains(p) && (*p != run || is_link(&run)));
        all
    };
    let mut left = remove(&its(dir));
    if !is_link(&run) {
        left.extend(remove(&its(&run)));
    }
    if !left.is_empty() {
        return left;
    }
    left = remove(&marks);
    if stays.is_empty() {
        left.extend(remove([&dir.to_path_buf()]));
    } else {
        // With something of a person's in it, it stays.
        let _ = std::fs::remove_dir(&run);
    }
    left
}

#[cfg(test)]
#[path = "in_project_tests.rs"]
mod tests;
