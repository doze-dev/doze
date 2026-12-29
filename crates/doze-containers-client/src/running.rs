//! Whether the engine's daemon runs, without starting it: where launchd holds the engine's socket, a `connect` alone
//! would start the daemon, so a client that follows the engine for as long as it runs (the app's hub, a stack's
//! daemon) dials only while this says one runs.

use std::path::Path;

/// Whether the engine's daemon runs: it holds `daemon.lock` beside its socket for as long as it lives (the test
/// the engine's own doctor makes). A shared lock that cannot be had means a daemon has it; one that can is let go
/// at once, and a daemon starting at that instant tries again.
#[must_use]
pub fn daemon_runs(socket: &Path) -> bool {
    let Some(file) = socket
        .parent()
        .and_then(|run| std::fs::File::open(run.join(crate::dirs::DAEMON_LOCK)).ok())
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

/// How long the system may take to say who has the lock.
const FOUND_WITHIN: std::time::Duration = std::time::Duration::from_secs(2);

/// The process of the engine's daemon that runs at `socket`, for a sentence about it: the one that has its lock open. It
/// asks `lsof`, so it is for when something is wrong. `None` also for a root service's, which only root may look at.
#[must_use]
pub fn daemon_pid(socket: &Path) -> Option<u32> {
    use std::io::Read as _;
    let lock = socket.parent()?.join(crate::dirs::DAEMON_LOCK);
    if !daemon_runs(socket) {
        return None;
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
