//! A program run for what it prints, with a limit on how long it may take: another doze asked its version, the login
//! shell asked its environment. A program that waits for something never holds doze up.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// What a program printed on stdout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub out: Vec<u8>,
    /// It ended by itself, with success.
    pub ok: bool,
}

/// Why there is no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsaid {
    /// It could not be started.
    Start(String),
    /// It was still at it at the limit, and was ended.
    Slow(Duration),
}

impl std::fmt::Display for Unsaid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unsaid::Start(e) => write!(f, "it could not be run: {e}"),
            Unsaid::Slow(d) => write!(f, "no answer within {} s", d.as_secs_f32()),
        }
    }
}

/// What `cmd` prints until it ends, asked for at most `limit`.
pub fn within(cmd: &mut Command, limit: Duration) -> Result<Said, Unsaid> {
    until(cmd, limit, |_| false)
}

/// Runs `cmd` in its own process group with nothing on its input, its output read until it ends or `done` says enough
/// came; the group is killed when it is still there at `limit` (a startup file that waits, or a program it left
/// running).
pub fn until(
    cmd: &mut Command,
    limit: Duration,
    done: impl Fn(&[u8]) -> bool,
) -> Result<Said, Unsaid> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(cmd, 0);
    let mut child = cmd.spawn().map_err(|e| Unsaid::Start(e.to_string()))?;
    let pid = child.id();
    let deadline = Instant::now() + limit;
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    if let Some(mut out) = child.stdout.take() {
        // On a thread of its own, so that neither a full pipe nor a silent program outlasts the limit.
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n @ 1..) = out.read(&mut buf) {
                if tx.send(buf.get(..n).unwrap_or_default().to_vec()).is_err() {
                    break;
                }
            }
        });
    }
    let mut out = Vec::new();
    let answered = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(chunk) => {
                out.extend(chunk);
                if done(&out) {
                    break true;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break true,
            Err(mpsc::RecvTimeoutError::Timeout) => break false,
        }
    };
    // Give it the rest of the time to end by itself, then end its whole group.
    while answered && Instant::now() < deadline {
        if !matches!(child.try_wait(), Ok(None)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let ended = child.try_wait();
    if matches!(ended, Ok(None)) {
        let _ = crate::process::kill_recorded(pid);
        let _ = child.wait();
    }
    if answered {
        let ok = matches!(ended, Ok(Some(status)) if status.success());
        Ok(Said { out, ok })
    } else {
        Err(Unsaid::Slow(limit))
    }
}
