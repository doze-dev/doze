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
