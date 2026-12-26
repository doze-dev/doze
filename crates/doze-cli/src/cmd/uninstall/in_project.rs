//! Taking a project's folder in the doze home away.

use super::files::{is_link, names_in, remove};
use doze_daemon::ctl::RunDir;
use doze_projects::FILE_NAME;
use std::io;
use std::path::{Path, PathBuf};

/// The daemon's lock in the project's folder `dir`.
pub(super) fn lock(dir: &Path) -> PathBuf {
    RunDir::of(dir).path().join("doze.daemon.lock")
}

/// Removes the project's folder `dir`, doze's record and the daemon's lock last: a run that is stopped here is finished by the
/// next, which knows the folder by them.
pub(super) fn take_apart(dir: &Path) -> Vec<(PathBuf, io::Error)> {
    let run = RunDir::of(dir).path().to_path_buf();
    let marks = [dir.join(FILE_NAME), lock(dir)];
    let its = |of: &Path| {
        let mut all = names_in(of);
        all.retain(|p| !marks.contains(p) && (*p != run || is_link(&run)));
        all
    };
    let mut left = remove(&its(dir));
    if !is_link(&run) {
        left.extend(remove(&its(&run)));
    }
    if left.is_empty() {
        left = remove(&marks);
        left.extend(remove([&dir.to_path_buf()]));
    }
    left
}
