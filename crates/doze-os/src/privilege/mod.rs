//! Running engines without administrator rights.
//!
//! Postgres refuses to start under an elevated Windows token ("Execution of PostgreSQL by a user with administrative
//! permissions is not permitted", W0), and initdb refuses root on Unix. So doze starts nothing privileged:
//!
//! - Windows: [`relaunch_unprivileged`] re-runs the current process with the Administrators and Power Users groups
//!   disabled (deny-only), as `pg_ctl` does, and waits for it. Everything that copy starts inherits a normal token.
//! - Unix: running as root is refused; there is no safe user to switch to.

use std::io;

mod admin;
pub mod begun;

pub use admin::{AdminError, admin, admin_supported, prompt};

#[cfg(windows)]
mod dacl;
#[cfg(unix)]
mod groups;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

/// Set in the environment of a re-launched copy, so it can never re-launch again.
pub const RELAUNCHED_ENV: &str = "DOZE_UNPRIVILEGED";

/// `script` as it is given to root's shell: it names its programs (`launchctl`, `cp`, `security`) and finds them in the
/// system's own folders and nowhere else, whatever `PATH` the person has: sudo and the administrator prompt may pass it on.
#[must_use]
pub fn as_root(script: &str) -> String {
    // NixOS has its programs in a folder of its own, which is root's too.
    let rest = if cfg!(target_os = "macos") {
        ""
    } else {
        ":/run/current-system/sw/bin"
    };
    format!("PATH=/usr/bin:/bin:/usr/sbin:/sbin{rest}; export PATH\n{script}")
}

/// Whether this process holds the rights engines refuse to run with: an enabled Administrators (or Power Users)
/// group on Windows, euid 0 on Unix.
pub fn is_privileged() -> io::Result<bool> {
    #[cfg(windows)]
    {
        windows::is_privileged()
    }
    #[cfg(unix)]
    {
        Ok(rustix::process::geteuid().is_root())
    }
}

/// Makes sure this process runs unprivileged. Call it first thing in `main`, before any thread starts.
///
/// - `Ok(None)`: already unprivileged; carry on.
/// - `Ok(Some(code))` (Windows only): an unprivileged copy of this process ran to completion with this exit code;
///   exit with it.
/// - `Err(_)`: privileged and nothing can be done (root on Unix, or a re-launched copy that is still privileged).
pub fn relaunch_unprivileged() -> io::Result<Option<i32>> {
    if !is_privileged()? {
        return Ok(None);
    }
    if std::env::var_os(RELAUNCHED_ENV).is_some() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "still privileged after dropping administrator rights",
        ));
    }
    #[cfg(windows)]
    {
        windows::relaunch().map(Some)
    }
    #[cfg(unix)]
    {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "doze does not run as root; run it as your own user",
        ))
    }
}

/// The real user and group ids of this process (not the effective ones: under sudo both are root's; `SUDO_UID` says
/// who asked). `None` on Windows, which has no numeric ids.
pub fn ids() -> Option<(u32, u32)> {
    #[cfg(unix)]
    {
        Some(unix::ids())
    }
    #[cfg(windows)]
    {
        None
    }
}

/// The home directory of the user with this uid, from the user database: for a program run under sudo, whose `HOME`
/// may be root's, to find the person's own. `None` on Windows, or when the user is unknown.
pub fn home_of(uid: u32) -> Option<std::path::PathBuf> {
    #[cfg(unix)]
    {
        unix::home_of(uid)
    }
    #[cfg(windows)]
    {
        let _ = uid;
        None
    }
}

/// Whether the person was put into the group of `file` (a socket they may not open) after this process's login began: a new
/// login may open it, this process never will. `false` on Windows, or when that is not known.
pub fn joined_since(file: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        groups::joined_since(file)
    }
    #[cfg(windows)]
    {
        let _ = file;
        false
    }
}

/// Whether this process may read and write `file`, as a connection to a socket needs. `false` when it is not there.
pub fn may_open(file: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use rustix::fs::Access;
        rustix::fs::access(file, Access::READ_OK | Access::WRITE_OK).is_ok()
    }
    #[cfg(windows)]
    {
        file.exists()
    }
}

/// For a program a person ran under sudo that works on their own files too (a set-up): this process becomes that person,
/// with all their groups, and starts again from the top (the same program, arguments and terminal, `HOME` theirs). It
/// returns only when there is nothing to change (not root, or root that no sudo made) or when it could not be done.
///
/// So root never writes under a person's home, where a link they made would lead it anywhere, and nothing there is left
/// root's. What needs root asks for it as it does for a run without sudo, which sudo's own timestamp then answers.
/// Call it before any thread starts. Nothing on Windows, where an elevated program is still the person's.
pub fn as_person() -> io::Result<()> {
    #[cfg(unix)]
    {
        unix::as_person()
    }
    #[cfg(windows)]
    {
        Ok(())
    }
}

/// Gives up root for good, becoming `uid`/`gid` (supplementary groups: `gid` alone). For a daemon started as root
/// to do one privileged thing (open a tunnel, add a route) and nothing else: call it before any thread starts, since
/// the change must cover the whole process. Checked afterwards: a process that could get root back is an error.
pub fn drop_root(uid: u32, gid: u32) -> io::Result<()> {
    if uid == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "drop_root: the user to become must not be root",
        ));
    }
    #[cfg(unix)]
    {
        unix::drop_root(uid, gid)
    }
    #[cfg(windows)]
    {
        let _ = gid;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "drop_root: there is no root to give up on Windows",
        ))
    }
}
