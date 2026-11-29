//! The checks [`super::adopt`] makes on a folder before it moves anything.

use crate::paths::{StackKey, absolute, real};
use std::fs::File;
use std::path::Path;

/// Whether the record in `key` names the project folder `root` (real path): a recorded folder must be `root`
/// itself; a recorded file must be in it. `Err` holds the recorded config (empty without a record).
pub(super) fn names(key: &StackKey, root: &Path) -> Result<(), String> {
    let Ok(Some(p)) = crate::load(key.dir()) else {
        return Err(String::new());
    };
    let recorded = real(&absolute(Path::new(&p.config)));
    let matches = if recorded.is_dir() {
        recorded == root
    } else {
        recorded.parent().map(real).as_deref() == Some(root)
    };
    if matches { Ok(()) } else { Err(p.config) }
}

/// Whether a daemon answers on `key`'s control socket.
pub fn live(key: &StackKey) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::net::UnixStream::connect(key.socket()).is_ok()
    }
    #[cfg(not(unix))]
    {
        key.socket().exists() && crate::daemon_pid(key).is_some_and(|p| p.alive)
    }
}

/// Whether `dir` holds a config file (`*.hcl`): it is a project folder, with a slug of its own.
pub(super) fn holds_hcl(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|e| e.path().extension().is_some_and(|x| x == "hcl") && e.path().is_file())
    })
}

/// Whether the state folder `key` is missing for adoption's purposes: absent, or holding only `run/` and a record
/// (what a stack lock taken first, or a move that failed half-way, leaves), with nothing running from it.
pub(super) fn effectively_missing(key: &StackKey) -> bool {
    let Ok(entries) = std::fs::read_dir(key.dir()) else {
        return !key.dir().exists();
    };
    let only = entries
        .flatten()
        .all(|e| e.file_name() == "run" || e.file_name() == crate::FILE_NAME);
    only && !live(key) && alive_pid(key).is_none()
}

/// A pid `key` recorded that is still alive: its daemon's (`run/doze.pid`), or an engine's (`run/backend-*.pid`, and
/// the files in `run/backend-*.pids/`). A crashed daemon can leave a database running from the folder.
pub(super) fn alive_pid(key: &StackKey) -> Option<u32> {
    if let Some(p) = crate::daemon_pid(key).filter(|p| p.alive) {
        return Some(p.pid);
    }
    let mut files = Vec::new();
    for e in std::fs::read_dir(key.run_dir())
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("backend-") {
            continue;
        }
        if name.ends_with(".pids") {
            files.extend(
                std::fs::read_dir(e.path())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|f| f.path()),
            );
        } else if name.ends_with(".pid") {
            files.push(e.path());
        }
    }
    files.into_iter().find_map(|f| {
        let text = std::fs::read_to_string(f).ok()?;
        let pid: u32 = text
            .lines()
            .next()?
            .trim()
            .parse()
            .ok()
            .filter(|&p| p > 0)?;
        doze_os::process::alive(pid).then_some(pid)
    })
}

/// The lock at `path`, taken if no one holds it (the file is made when missing); `None` if someone does or it cannot
/// be opened.
pub(super) fn try_lock(path: &Path) -> Option<File> {
    std::fs::create_dir_all(path.parent()?).ok()?;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok()?;
    f.try_lock().ok().map(|()| f)
}
