//! A stack's state folder, looked at from outside its daemon: whose daemon runs there and for which project, that daemon
//! stopped, the folder deleted.
//!
//! What runs in a folder is decided by the lock its daemon holds for its whole life (`doze.daemon.lock`), with its pid and
//! mark in it, and by nothing else: no pid file, no list of the system's processes. A process list says neither which home
//! a daemon is of, nor what a path in it means, nor that a daemon is starting.

use crate::ctl::{RunDir, StackLock};
use crate::{LockHolder, entry, lock_holder, stop_leftovers, stopping};
use doze_projects::after_restart::Ended;
use doze_projects::{StackKey, deleted, shared};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Past a daemon's whole stop: at most 20 s for a reset under way to end (`WORK_WAIT`), then dependants before what they
/// need, every wave under one deadline (doze-engine's `SHUTDOWN_LIMIT`), then what is left all at once, each with the time
/// it declares (`REST_WAIT`), then the last kills and its runtime's end.
pub const STOP_WAIT: Duration = Duration::from_secs(20 + 10)
    .saturating_add(doze_engine::SHUTDOWN_LIMIT)
    .saturating_add(doze_engine::REST_WAIT);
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

/// How the last daemon of the state folder `dir` ended, by what it left there.
#[must_use]
pub fn ended(dir: &Path) -> Ended {
    if runs(dir) != Runs::Nothing {
        return Ended::Runs;
    }
    let Some(pid) = doze_projects::daemon_pid(&StackKey::new(dir)).map(|p| p.pid) else {
        return Ended::InOrder;
    };
    match crate::stopping::was_asked(dir, pid) {
        true => Ended::MidStop,
        false => Ended::Killed,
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

/// The project folder that the daemon of `dir` serves, or the last one served; `None` when none said (an older doze), or
/// when `dir` is not that project's folder.
#[must_use]
pub fn serves(dir: &Path) -> Option<PathBuf> {
    said_to_serve(dir).filter(|p| StackKey::new(dir).is_for(p))
}

/// The folder that the lock in `dir` names. A line without its end was cut short, and names another one.
pub(crate) fn said_to_serve(dir: &Path) -> Option<PathBuf> {
    // Only of a file: a pipe by that name would be waited for.
    let lock = doze_os::fs::open_lock_to_look(&dir.join("run/doze.daemon.lock")).ok()?;
    let said = io::read_to_string(lock).ok()?;
    let mut whole = said
        .split_inclusive('\n')
        .filter_map(|l| l.strip_suffix('\n'));
    let folder = whole.find_map(|l| l.strip_prefix(SERVES))?;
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
    let all = doze_engine::leftovers::still_there(RunDir::of(dir).path());
    all.into_iter().map(|(_, pid)| pid).collect()
}

/// Ends the daemon `pid` of `dir` where it stands (SIGKILL), for one that does not end when it is told to. Only the process
/// that is proven at this moment: it holds the folder's lock, by the pid and the mark that it wrote there, and leads its
/// own group, and the lock names no other project. No pid file is believed, for its number may be another program's by now. What it ran runs on
/// ([`crate::left_running`]).
///
/// # Errors
/// It cannot be proven, so nothing was killed; or it could not be.
pub fn kill(dir: &Path, pid: u32) -> Result<(), String> {
    let key = StackKey::new(dir);
    // A data folder of its own (`data_dir`) has a name that says nothing of the project.
    let others = said_to_serve(dir).filter(|p| !key.project_name().is_empty() && !key.is_for(p));
    if let Some(project) = others {
        return Err(format!(
            "pid {pid} says that it is the daemon of {}, another project, so it was not killed",
            project.display()
        ));
    }
    match lock_holder(dir) {
        LockHolder::Named {
            pid: holder,
            mark: Some(mark),
        } if holder == pid && is_it(pid, &mark) => {
            doze_os::process::kill(pid).map_err(|e| format!("pid {pid} could not be killed: {e}"))
        }
        LockHolder::Nobody => Ok(()),
        _ => Err(format!(
            "pid {pid} could not be proven to be this stack's daemon, so it was not killed"
        )),
    }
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
    if shared_by_projects(dir) {
        return Err(format!(
            "pid {pid} runs the containers that projects share; it was not stopped"
        ));
    }
    let there = || doze_os::identity::mark(pid).is_some_and(|now| now == mark);
    match runs(dir) {
        Runs::Daemon { pid: p, mark: m } if p == pid && m == mark => {
            stopping::ask(dir, pid)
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
                "pid {pid} is stopping {} ({so_far} s so far)",
                match stopping::waits_for(dir, pid) {
                    Some(names) if !names.is_empty() => names.join(", "),
                    _ => "what it runs".into(),
                }
            ));
        }
        std::thread::sleep(POLL);
    }
    if let Some(done) = stop_leftovers(dir, say)? {
        say(done);
    }
    Ok(recorded(dir))
}

/// [`may_be_shared`], for the home that `dir` is in.
#[must_use]
pub fn shared_by_projects(dir: &Path) -> bool {
    let home = dir.parent().and_then(Path::parent);
    home.is_some_and(|home| may_be_shared(home, dir))
}

/// Whether `dir` may be the folder of the daemon for the containers that projects share: known by its place and its record,
/// or, once both are lost, by its name, unless it is known to be a project's (whose folder is called `shared` too). One that
/// only may be is not deleted.
#[must_use]
pub fn may_be_shared(home: &Path, dir: &Path) -> bool {
    let named = |n: &std::ffi::OsStr| {
        let name = n.to_string_lossy().to_lowercase();
        name.strip_prefix(shared::NAME)
            .is_some_and(|rest| rest.starts_with('-'))
    };
    let its = |p: PathBuf| shared::is_config(home, &p.join("doze.hcl"));
    let a_projects = || StackKey::new(dir).record().exists() || serves(dir).is_some();
    shared::is_state(home, dir)
        || said_to_serve(dir).is_some_and(its)
        || (dir.file_name().is_some_and(named) && !a_projects())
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

/// The locks that `doze up` and a daemon take, both held: nothing starts in the folder meanwhile.
struct Locks {
    _starts: StackLock,
    held: entry::DaemonLock,
    /// What the folder's lock said before: taking it wipes that.
    served: Option<PathBuf>,
}

impl Locks {
    fn take(dir: &Path) -> Result<Locks, String> {
        let failed = |e: io::Error| format!("could not be locked: {e}");
        let run = RunDir::of(dir);
        let starts = StackLock::try_take(&run)
            .map_err(failed)?
            .ok_or("is in use: a doze up, run or down is at work on it")?;
        let served = said_to_serve(dir);
        let held = entry::daemon_lock(&run).map_err(|e| format!("is in use: {e}"))?;
        let locks = Locks {
            _starts: starts,
            held,
            served,
        };
        locks.say("down", locks.served.as_deref()).map_err(failed)?;
        Ok(locks)
    }

    /// Writes in the daemon's lock who has it, and the project that the folder is for.
    fn say(&self, who: &str, project: Option<&Path>) -> io::Result<()> {
        entry::write_holder(&self.held, &format!("{who}{}", serves_line(project)))
    }
}

/// Takes the stack of `dir` off doze's list, its data untouched: its record goes, and its stale control files. Where its
/// project is stays written down in the lock, as an older doze did not: its data is nobody's otherwise, and is offered for
/// deletion. No daemon may run there.
///
/// # Errors
/// It is still on the list, and why.
pub fn forget(dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Ok(());
    }
    let locks = Locks::take(dir).map_err(|why| format!("{} {why}", dir.display()))?;
    let recorded = || {
        let record = doze_projects::load(dir).ok().flatten()?;
        let folder = project_of(Path::new(&record.config)).filter(|_| !record.config.is_empty())?;
        StackKey::new(dir).is_for(&folder).then_some(folder)
    };
    if let Some(project) = serves(dir).or_else(recorded) {
        locks
            .say("down", Some(&project))
            .map_err(|e| format!("writing down where its project is: {e}"))?;
    }
    let key = StackKey::new(dir);
    match std::fs::remove_file(key.record()) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            return Err(format!("removing {}: {e}", key.record().display()));
        }
        _ => {}
    }
    for stale in [key.socket(), key.pid_file()] {
        let _ = std::fs::remove_file(stale);
    }
    Ok(())
}

/// Deletes the state folder `dir` of the home `home`, with everything in it. Under the locks that `doze up` and a daemon
/// take everything is looked at again, and the folder gets a name that no stack's has ([`doze_projects::deleted`]); only then
/// is it deleted. So neither a daemon that is starting nor a folder that became a stack's since a list showed it loses
/// anything, and a stack that starts while the files go has a new folder. What a deletion that was cut short left is
/// deleted as well.
///
/// # Errors
/// It is not deleted, or not all of it, and why.
pub fn delete(home: &Path, dir: &Path) -> Result<(), String> {
    // First, so that no lock file is made where doze has none.
    if let Some(why) = kept(home, dir) {
        return Err(why);
    }
    let aside = match deleted::is_remnant(dir) {
        true => dir.to_path_buf(),
        false => set_aside(home, dir)?,
    };
    doze_os::fs::remove_whole(&aside).map_err(|e| {
        format!(
            "deleting {}: {e}; what is left of it is in {}",
            dir.display(),
            aside.display()
        )
    })
}

/// Gives `dir` the name that no stack's folder has, under its locks; that name.
fn set_aside(home: &Path, dir: &Path) -> Result<PathBuf, String> {
    let busy = |why: String| format!("{} {why}; nothing was deleted", dir.display());
    // Before the locks in the folder, as whoever moves one takes them: another may move a project's data here.
    let _alone =
        doze_projects::moves::alone(home).map_err(|why| busy(format!("is in use: {why}")))?;
    // Again, as it may have been waited for: no lock file is made where doze has none.
    if let Some(why) = kept(home, dir) {
        return Err(why);
    }
    let locks = Locks::take(dir).map_err(busy)?;
    if let Some(why) = kept(home, dir) {
        return Err(why);
    }
    let aside = deleted::name_for(dir).ok_or_else(|| busy("could not be renamed".into()))?;
    // Windows renames no folder with an open file in it, so whoever takes the lock after this keeps the folder.
    let locks = if !doze_os::fs::moves_open() {
        drop(locks);
        None
    } else {
        Some(locks)
    };
    doze_os::fs::rename_folder(dir, &aside)
        .map_err(|e| busy(format!("could not be renamed: {e}")))?;
    // A stack that was made here since the locks were let go of keeps its folder.
    if locks.is_none() && StackKey::new(&aside).record().try_exists().unwrap_or(true) {
        return Err(match doze_os::fs::rename_folder(&aside, dir) {
            Ok(()) => busy("belongs to a listed stack".into()),
            Err(e) => busy(format!("is at {} now: {e}", aside.display())),
        });
    }
    // Not before: until now a stack that starts would have had this folder.
    drop(locks);
    Ok(aside)
}
