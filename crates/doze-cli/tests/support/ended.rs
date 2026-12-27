//! Ends the daemon a test started: asked to stop, and waited for. It goes by the pid file alone, which proves nothing of whose
//! the pid is; so it is for tests, and `doze down` identifies what it signals.

use doze_daemon::ctl::{RunDir, pid};
use std::time::{Duration, Instant};

/// `Ok(false)` when none was running, `Ok(true)` once it has gone.
pub(crate) fn stop(run: &RunDir) -> Result<bool, String> {
    let Some(pid) = pid(run) else {
        return Ok(false);
    };
    doze_os::process::ask_to_stop(pid).map_err(|e| format!("signalling daemon: {e}"))?;
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(140) {
        if !doze_os::process::alive(pid) {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("daemon (pid {pid}) did not stop"))
}
