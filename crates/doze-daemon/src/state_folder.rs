//! A stack's state folder, looked at from outside its daemon: whose daemon runs there and for which project, that daemon
//! stopped, the folder deleted.
//!
//! What runs in a folder is decided by the lock its daemon holds for its whole life (`doze.daemon.lock`), with its pid and
//! mark in it, and by nothing else: no pid file, no list of the system's processes. A process list says neither which home
//! a daemon is of, nor what a path in it means, nor that a daemon is starting.

use crate::{LockHolder, ctl::RunDir, entry, lock_holder, stop_leftovers};
use doze_projects::{StackKey, shared};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Past a daemon's whole stop: at most 20 s for a reset under way to end (`WORK_WAIT`), then dependants before what they
/// need, every wave under one 120 s deadline (doze-engine's `SHUTDOWN_LIMIT`), then at most 5 s for the kills and hurried
/// stops it makes at the deadline, then its runtime's 5 s.
pub const STOP_WAIT: Duration = Duration::from_secs(160);
const POLL: Duration = Duration::from_millis(100);
/// How often a stop says that it still waits.
const SAY_EVERY: Duration = Duration::from_secs(5);
/// A process's start time is read to the second; the pid file is written just after the start.
const START_SLACK: Duration = Duration::from_secs(2);

/// What runs in a state folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Runs {
    #[default]
    Nothing,
    /// A daemon, proven: the process with this pid and this mark holds the folder's lock.
    Daemon { pid: u32, mark: String },
    /// Something may: the lock is held by nobody who can be proven, or the pid file names a process that can be the daemon
    /// of an older doze.
    Somebody,
}

/// What runs in the state folder `dir`.
#[must_use]
pub fn runs(dir: &Path) -> Runs {
    let mark = match lock_holder(dir) {
        LockHolder::Nobody if by_pid_file(dir).is_none() => return Runs::Nothing,
        LockHolder::Named { mark, .. } => mark,
        _ => None,
    };
    match (identify(dir), mark) {
        (Some(pid), Some(mark)) => Runs::Daemon { pid, mark },
        _ => Runs::Somebody,
    }
}

/// The daemon's pid, if a daemon can be proven. A daemon holds the stack's lock for its whole life and writes in it
/// its pid and the identity mark of its process: the daemon is the process that has that pid and that mark now, and
/// leads its own group. No clock and no pid file is asked, so a daemon still starting is known too, and a pid that a
/// dead daemon left in the lock or the pid file, now another process's, is not. A lock nobody holds proves that no
/// daemon runs, and nothing is then signalled. A holder that wrote no mark (a daemon of an older doze) is known as
/// before, by the pid file.
#[must_use]
pub fn identify(dir: &Path) -> Option<u32> {
    match lock_holder(dir) {
        LockHolder::Named {
            pid,
            mark: Some(mark),
        } => is_it(pid, &mark).then_some(pid),
        LockHolder::Named { pid, mark: None } => by_pid_file(dir).filter(|p| *p == pid),
        LockHolder::Unnamed => by_pid_file(dir),
        LockHolder::Nobody | LockHolder::Unknown => None,
    }
}

fn is_it(pid: u32, mark: &str) -> bool {
    doze_os::identity::mark(pid).is_some_and(|now| now == mark)
        && doze_os::process::leads_own_group(pid)
}

/// The pid file's pid when its process is alive, started before the file was written, and leads its own group.
fn by_pid_file(dir: &Path) -> Option<u32> {
    let key = StackKey::new(dir);
    let pid = doze_projects::daemon_pid(&key).filter(|p| p.alive)?.pid;
    let written = std::fs::metadata(key.pid_file())
        .and_then(|m| m.modified())
        .ok()?;
    let started = doze_os::process::started_at(pid)?;
    let started_before = started
        <= written
            .checked_add(START_SLACK)
            .unwrap_or(SystemTime::UNIX_EPOCH);
    (doze_os::process::leads_own_group(pid) && started_before).then_some(pid)
}

/// The project folder that the daemon of `dir` serves, or the last one served; `None` when none said (an older doze).
#[must_use]
pub fn serves(dir: &Path) -> Option<PathBuf> {
    let said = std::fs::read_to_string(dir.join("run/doze.daemon.lock")).ok()?;
    let folder = said.lines().find_map(|l| l.strip_prefix(SERVES))?;
    Some(PathBuf::from(folder)).filter(|p| p.is_absolute())
}

const SERVES: &str = "serves ";

/// The line of the lock that [`serves`] reads, for the project folder `folder`; nothing for one that a line cannot say.
pub(crate) fn serves_line(folder: Option<&Path>) -> String {
    let said = folder.and_then(Path::to_str);
    said.filter(|f| !f.contains(['\n', '\r']))
        .map_or_else(String::new, |f| format!("\n{SERVES}{f}"))
}

/// The folder of the project whose doze.hcl is at `config`, which may be that folder itself.
pub(crate) fn project_of(config: &Path) -> Option<PathBuf> {
    let config = std::path::absolute(config).ok()?;
    let folder = match config.is_dir() {
        true => &config,
        false => config.parent()?,
    };
    Some(std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf()))
}

/// The processes that the records in `dir` name and that are not proven gone: what a daemon runs, or left running.
#[must_use]
pub fn recorded(dir: &Path) -> Vec<u32> {
    doze_engine::leftovers::still_there(RunDir::of(dir).path())
}

/// Stops the daemon of `dir` as `doze down` does: it is asked, and waited for as long as its whole stop can take, and never
/// killed. What it left running is stopped too. The answer is what still runs all the same. `say` hears what is waited for.
///
/// # Errors
/// Nothing was asked to stop, or the daemon is still stopping, or another one runs there by now.
pub fn stop(
    dir: &Path,
    (pid, mark): (u32, &str),
    say: &mut dyn FnMut(String),
) -> Result<Vec<u32>, String> {
    let there = || doze_os::identity::mark(pid).is_some_and(|now| now == mark);
    match runs(dir) {
        Runs::Daemon { pid: p, mark: m } if p == pid && m == mark => {
            doze_os::process::terminate(pid)
                .map_err(|e| format!("pid {pid} could not be asked to stop: {e}"))?;
        }
        _ if there() => {
            return Err(format!(
                "pid {pid} could not be proven to be the daemon of {}; nothing was stopped",
                dir.display()
            ));
        }
        _ => {}
    }
    let asked = Instant::now();
    let mut said = asked;
    while there() {
        if asked.elapsed() > STOP_WAIT {
            return Err(format!(
                "pid {pid} has not stopped within {} s; it was asked to, and was not killed",
                STOP_WAIT.as_secs()
            ));
        }
        if said.elapsed() >= SAY_EVERY {
            said = Instant::now();
            let so_far = asked.elapsed().as_secs();
            say(format!(
                "pid {pid} is stopping what it runs ({so_far} s so far)"
            ));
        }
        std::thread::sleep(POLL);
    }
    if let Some(done) = stop_leftovers(dir, say)? {
        say(done);
    }
    Ok(recorded(dir))
}

/// Whether `dir` may be the folder of the daemon for the containers that projects share: known by its place and its record,
/// or, once both are lost, by its name. One that only may be is not deleted.
#[must_use]
pub fn may_be_shared(home: &Path, dir: &Path) -> bool {
    let named = |n: &std::ffi::OsStr| {
        let name = n.to_string_lossy().to_lowercase();
        name.strip_prefix(shared::NAME)
            .is_some_and(|rest| rest.starts_with('-'))
    };
    shared::is_state(home, dir)
        || dir.file_name().is_some_and(named)
        || serves(dir).is_some_and(|p| shared::is_config(home, &p.join("doze.hcl")))
}

/// Why the state folder `dir` of the home `home` is not to be deleted, whatever a list said; `None` when nothing speaks
/// against it. Whether a daemon runs in it is not looked at.
fn kept(home: &Path, dir: &Path) -> Option<String> {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    let inside = real(&home.join("projects")).is_some_and(|projects| {
        let parent = dir.parent().and_then(real);
        parent == Some(projects) && dir.file_name().is_some()
    });
    // A link is not followed: what it leads to is nobody's state folder.
    let folder = std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir());
    let why = if !inside || !folder {
        "is not a doze state folder"
    } else if StackKey::new(dir).record().try_exists().unwrap_or(true) {
        "belongs to a listed stack"
    } else if may_be_shared(home, dir) {
        "keeps doze's record of the containers that projects share"
    } else if by_pid_file(dir).is_some() || !recorded(dir).is_empty() {
        "is in use: something of its stack still runs"
    } else {
        return None;
    };
    Some(format!("{} {why}; nothing was deleted", dir.display()))
}

/// Deletes the state folder `dir` of the home `home`, with everything in it. The locks that `doze up` and a daemon take are
/// held meanwhile, and everything is looked at again under them, so neither a daemon that is starting nor a folder that
/// became a stack's since a list showed it loses anything.
///
/// # Errors
/// It is not deleted, and why.
pub fn delete(home: &Path, dir: &Path) -> Result<(), String> {
    // First, so that no lock file is made where doze has none.
    if let Some(why) = kept(home, dir) {
        return Err(why);
    }
    let busy = |why: &str| format!("{} {why}; nothing was deleted", dir.display());
    let failed = |e: io::Error| busy(&format!("could not be locked: {e}"));
    let run = RunDir::of(dir);
    doze_os::fs::private_dir(run.path()).map_err(failed)?;
    let _starts = crate::ctl::StackLock::try_take(&run)
        .map_err(failed)?
        .ok_or_else(|| busy("is in use: a doze up, run or down is at work on it"))?;
    let served = serves(dir);
    let held = entry::daemon_lock(&run).map_err(|e| busy(&format!("is in use: {e}")))?;
    let said = format!("deleting{}", serves_line(served.as_deref()));
    entry::write_holder(&held, &said).map_err(failed)?;
    if let Some(why) = kept(home, dir) {
        return Err(why);
    }
    std::fs::remove_dir_all(dir).map_err(|e| format!("deleting {}: {e}", dir.display()))
}
