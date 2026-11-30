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

/// Whether `dir` holds a `doze.hcl`: it is a project folder, with a slug of its own.
pub(super) fn holds_doze_hcl(dir: &Path) -> bool {
    dir.join("doze.hcl").is_file()
}

/// What the new state folder holds, for adoption.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NewState {
    /// It does not exist.
    Absent,
    /// Only `run/` and a record (what a stack lock taken first, or a move that failed half-way, leaves), with nothing
    /// answering or recorded alive. Its locks decide whether anyone is starting in it.
    OnlyRun,
    /// It holds state, or something runs from it.
    InUse,
}

/// What the state folder `key` holds ([`NewState`]).
pub(super) fn new_state(key: &StackKey) -> NewState {
    let Ok(entries) = std::fs::read_dir(key.dir()) else {
        return if key.dir().exists() {
            NewState::InUse
        } else {
            NewState::Absent
        };
    };
    let only = entries
        .flatten()
        .all(|e| e.file_name() == "run" || e.file_name() == crate::FILE_NAME);
    if only && !live(key) && alive_pid(key).is_none() {
        NewState::OnlyRun
    } else {
        NewState::InUse
    }
}

/// `<when>` as `YYYYMMDDTHHMMSSZ`, for a folder set aside.
pub(super) fn stamp(when: std::time::SystemTime) -> String {
    let t = time::OffsetDateTime::from(when);
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second()
    )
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
