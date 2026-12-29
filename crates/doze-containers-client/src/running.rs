//! Whether the engine's daemon runs, without starting it: where launchd holds the engine's socket, a `connect` alone
//! would start the daemon, so a client that follows the engine for as long as it runs (the app's hub, a stack's
//! daemon) dials only while this says one runs.

use std::path::Path;

/// Whether the engine's daemon runs: it holds `daemon.lock` beside its socket for as long as it lives (the test
/// the engine's own doctor makes). A shared lock that cannot be had means a daemon has it; one that can is let go
/// at once, and a daemon starting at that instant tries again.
#[must_use]
pub fn daemon_runs(socket: &Path) -> bool {
    is_held(socket, crate::dirs::DAEMON_LOCK)
}

/// Whether the virtual machine of the engine at `socket` runs. It outlives an engine that was killed, with the containers in
/// it. Asked while no engine runs, which alone starts one. A system without a virtual machine has none.
#[must_use]
pub fn machine_runs(socket: &Path) -> bool {
    is_held(socket, crate::dirs::MACHINE_LOCK)
}

/// Whether somebody has the lock `name` beside `socket`.
fn is_held(socket: &Path, name: &str) -> bool {
    let Some(file) = socket
        .parent()
        .and_then(|run| std::fs::File::open(run.join(name)).ok())
    else {
        return false;
    };
    match file.try_lock_shared() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(std::fs::TryLockError::WouldBlock) => true,
        Err(std::fs::TryLockError::Error(_)) => false,
    }
}

#[cfg(target_os = "linux")]
#[path = "lock_holder.rs"]
pub(crate) mod lock_holder;

/// The process that has the file `device:inode` for itself, in the text of Linux's `/proc/locks`.
#[cfg(any(target_os = "linux", test))]
fn locked_by(locks: &str, file: &str) -> Option<u32> {
    locks.lines().find_map(|line| {
        // "2: FLOCK  ADVISORY  WRITE 4254 00:1a:77 0 EOF"; one that only waits has "->" after its number.
        let mut words = line.split_whitespace().skip(1);
        let has = words.next() == Some("FLOCK") && words.nth(1) == Some("WRITE");
        let pid = words.next()?.parse().ok().filter(|pid| *pid != 0)?;
        (has && words.next() == Some(file)).then_some(pid)
    })
}

/// How long the system may take to say who has the lock.
const FOUND_WITHIN: std::time::Duration = std::time::Duration::from_secs(2);

/// The process of the engine's daemon that runs at `socket`, for a sentence about it: the one that has its lock. Where the
/// kernel does not say (it does on Linux) this asks `lsof`, so it is for when something is wrong.
#[must_use]
pub fn daemon_pid(socket: &Path) -> Option<u32> {
    use std::io::Read as _;
    let lock = socket.parent()?.join(crate::dirs::DAEMON_LOCK);
    if !daemon_runs(socket) {
        return None;
    }
    #[cfg(target_os = "linux")]
    if let Some(pid) = lock_holder::pid(&lock) {
        return Some(pid);
    }
    let mut lsof = std::process::Command::new("lsof")
        .args(["-w", "-t", "--"])
        .arg(&lock)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let until = std::time::Instant::now() + FOUND_WITHIN;
    while matches!(lsof.try_wait(), Ok(None)) {
        if std::time::Instant::now() > until {
            // It looks at every disk, and one of them may not answer.
            let _ = lsof.kill();
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut said = String::new();
    lsof.stdout.take()?.read_to_string(&mut said).ok()?;
    let mut pids = said.lines().filter_map(|l| l.trim().parse().ok());
    // More than one: a program that the engine starts at this moment has a copy.
    pids.next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_says_who_has_a_lock() {
        let locks = "1: POSIX  ADVISORY  WRITE 11 00:1a:77 0 EOF\n\
                     2: FLOCK  ADVISORY  WRITE 4254 00:1a:77 0 EOF\n\
                     2: -> FLOCK  ADVISORY  READ 12 00:1a:77 0 EOF\n\
                     3: FLOCK  ADVISORY  READ 13 00:1a:78 0 EOF\n\
                     4: FLOCK  ADVISORY  WRITE 0 00:1a:79 0 EOF\n";
        assert_eq!(locked_by(locks, "00:1a:77"), Some(4254));
        assert_eq!(locked_by(locks, "00:1a:78"), None, "it only reads");
        assert_eq!(locked_by(locks, "00:1a:79"), None, "of another namespace");
        assert_eq!(locked_by(locks, "00:1b:77"), None, "on another disk");
    }
}
