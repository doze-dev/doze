//! An engine's data folder, for a module that keeps one: whether the engine's data is in it, putting freshly made data
//! in place, and whether a server is already running on it. Each answers "not sure" with an error: a module that
//! remakes or starts on a data folder must never take a failed look for "nothing there".

use crate::help::{clear_stale, io_error};
use crate::module::Result;
use doze_module_proto::msg::error::{Error, ErrorKind};

/// Whether the file `marker` (the one that says "this folder holds the engine's data", such as `PG_VERSION`) is
/// there. `Ok(false)` only when the system says nothing is at that path. Anything else that is not a readable plain
/// file (a failed look, a dangling link, a folder) is an error naming the path: a module that deletes or remakes a
/// data folder on "absent" must never take "could not look" for it.
pub fn marker_present(marker: &std::path::Path) -> Result<bool> {
    match std::fs::symlink_metadata(marker) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(io_error("looking for", marker)(e)),
        Ok(_) => match std::fs::metadata(marker) {
            Ok(m) if m.is_file() => Ok(true),
            Ok(_) => Err(not_data(marker, "it is not a file")),
            Err(e) => Err(io_error("looking at", marker)(e)),
        },
    }
}

/// The refusal for something at `path` that is not the engine's data. It says that nothing was deleted, and the
/// two ways on, each one command: wait for what is still filling it and start again, or set it aside so new data
/// is made.
fn not_data(path: &std::path::Path, why: &str) -> Error {
    let at = path.display();
    Error::new(
        ErrorKind::Invalid,
        format!(
            "{at}: {why}. doze has deleted nothing and will not make new data over it. If a copy or restore into \
             it is still running, or its disk is not mounted, start this again once it is there. To keep what is \
             there and start with new data, set it aside: `mv '{at}' '{at}.kept'`, then start this again"
        ),
    )
}

/// Puts the freshly made data folder `staging` at `dir`. Only a `dir` that is absent, or a real folder with nothing
/// in it, is replaced: one that holds anything, or is a link, is left exactly as it is and the error names it. The
/// caller removes `staging` afterwards either way.
pub fn place_made(staging: &std::path::Path, dir: &std::path::Path) -> Result<()> {
    match std::fs::symlink_metadata(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(io_error("looking at", dir)(e)),
        Ok(m) if !m.is_dir() => return Err(not_data(dir, "it is not a folder")),
        Ok(_) => {
            let mut entries = std::fs::read_dir(dir).map_err(io_error("reading", dir))?;
            match entries.next() {
                None => std::fs::remove_dir(dir).map_err(io_error("removing the empty", dir))?,
                Some(Ok(_)) => {
                    return Err(not_data(
                        dir,
                        "it holds files but not the engine's data as doze makes it",
                    ));
                }
                Some(Err(e)) => return Err(io_error("reading", dir)(e)),
            }
        }
    }
    std::fs::rename(staging, dir).map_err(io_error("placing", dir))
}

/// The check an engine with a pid file gets before it is started. `Err` while the file's process is the server that
/// wrote it and still runs: a second server on the same data would fail on the first one's lock, or worse, not fail.
/// Otherwise the file is stale and is removed. `pid_file`'s first line is the pid.
///
/// The file is stale when its process is gone or another user's. A live process of this user is taken for another
/// one that was given the same number (as happens after the machine restarts) only on two signs together: its
/// command line names neither the pid file nor the folder it is in, and it started after the file was written.
/// Either sign alone is doubt, and doubt refuses the start: a step of the clock can make a running server seem
/// younger than its file, and removing a running server's pid file lets a second one start on its data.
pub fn refuse_running(pid_file: &std::path::Path, name: &str) -> Result<()> {
    let pid = std::fs::read_to_string(pid_file)
        .ok()
        .and_then(|t| t.lines().next().and_then(|l| l.trim().parse::<u32>().ok()))
        .filter(|p| doze_os::process::alive_own(*p))
        .filter(|p| wrote(*p, pid_file));
    let Some(pid) = pid else {
        return clear_stale(pid_file);
    };
    Err(Error::new(
        ErrorKind::Unavailable,
        format!(
            "instance {name:?} is already running as pid {pid}, which doze did not start in this run. Stop it \
             (`kill {pid}`), then wake {name} again. If pid {pid} is something else, remove {}",
            pid_file.display()
        ),
    ))
}

/// How much later than its pid file a server may seem to have started: the two clocks are read to the second.
const PID_FILE_SLACK: std::time::Duration = std::time::Duration::from_secs(5);

/// Whether process `pid` can be the one that wrote `pid_file`. False only when both signs say it is not (see
/// [`refuse_running`]); true whenever either cannot be read.
fn wrote(pid: u32, pid_file: &std::path::Path) -> bool {
    let Some(command) = doze_os::identity::command(pid) else {
        return true;
    };
    if names(&command, pid_file) {
        return true;
    }
    let written = std::fs::metadata(pid_file).and_then(|m| m.modified()).ok();
    match (doze_os::process::started_at(pid), written) {
        (Some(started), Some(written)) => started <= written + PID_FILE_SLACK,
        _ => true,
    }
}

/// Whether `command` names `pid_file` or the folder it is in, as given or with links resolved (a server is started
/// with its data folder or its pid file among its arguments).
fn names(command: &str, pid_file: &std::path::Path) -> bool {
    let folder = pid_file.parent();
    let resolved = folder.and_then(|f| f.canonicalize().ok());
    [Some(pid_file), folder, resolved.as_deref()]
        .into_iter()
        .flatten()
        .map(|p| p.to_string_lossy())
        .any(|p| !p.is_empty() && command.contains(p.as_ref()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("dzm-help-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap_or_default();
        d
    }

    /// A pid file whose process started before it was written is a running server and is refused, with the file
    /// kept; the same pid in a file written long before that process started is another process, and the file goes.
    #[test]
    fn a_pid_file_is_refused_only_while_its_own_server_runs() {
        if doze_os::process::started_at(std::process::id()).is_none() {
            return;
        }
        let d = scratch("pid");
        let file = d.join("postmaster.pid");
        std::fs::write(&file, format!("{}\n/data\n", std::process::id())).unwrap_or_default();
        let err = refuse_running(&file, "db")
            .err()
            .map(|e| e.message)
            .unwrap_or_default();
        assert!(err.contains("already running as pid"), "{err}");
        assert!(file.exists());
        let long_ago =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        let set = std::fs::File::options()
            .write(true)
            .open(&file)
            .and_then(|f| f.set_modified(long_ago));
        assert!(set.is_ok());
        assert!(
            refuse_running(&file, "db").is_ok(),
            "a reused pid is not the server"
        );
        assert!(!file.exists(), "the stale file is removed");
        std::fs::write(&file, "1999999999\n").unwrap_or_default();
        assert!(
            refuse_running(&file, "db").is_ok() && !file.exists(),
            "a dead pid"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A step of the clock makes a running server seem to have started after its pid file. Its command line still
    /// names its data folder, so it is the server: the start is refused and the file is kept. Removing it would let
    /// a second server start on the same data.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_running_server_keeps_its_pid_file_whatever_the_clocks_say() {
        let d = scratch("stepped");
        let file = d.join("postmaster.pid");
        // A stand-in server: a process whose arguments name its data folder, as `postgres -D <folder>` does. It waits
        // in the shell itself: a shell given one program to run becomes that program, whose arguments name nothing.
        let mut server = std::process::Command::new("/bin/sh")
            .args(["-c", "read _", "server", "-D"])
            .arg(&d)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::fs::write(&file, format!("{}\n", server.id())).unwrap();
        let long_ago =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        let f = std::fs::File::options().write(true).open(&file).unwrap();
        f.set_modified(long_ago).unwrap();
        let refused = refuse_running(&file, "db");
        let _ = server.kill();
        let _ = server.wait();
        assert!(
            refused.is_err(),
            "a running server was taken for a stranger"
        );
        assert!(file.exists(), "its pid file was removed");
        let _ = std::fs::remove_dir_all(&d);
    }
}
