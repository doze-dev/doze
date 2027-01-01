//! A program fixd runs with a bound on how long it waits for it ([`super::Machine::run_within`]).
//!
//! The wait is a poll of the child (`try_wait`, every [`POLL`]) on fixd's own thread, never a thread per program: a
//! program still running at the bound is kept in [`Running`], looked at again on each turn of fixd's loop, and reaped
//! when it exits, so it leaves no zombie. fixd does not exit while one is left (launchd would end it with fixd's job).
//! One still running [`GIVE_UP`] after it was started is stuck, and is killed then, and reaped.

use super::Waited;
use super::one_line;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// How long a program left running is given before fixd kills it: `launchctl kickstart` waits out netd's throttle
/// (10 s) at most; one still running a minute after it was started is stuck, and fixd would never exit for it.
pub(super) const GIVE_UP: Duration = Duration::from_secs(60);

/// How often a wait looks whether its program has exited.
const POLL: Duration = Duration::from_millis(10);

/// The programs fixd left running at their bound, each with when it was started.
#[derive(Debug)]
pub(super) struct Running {
    late: Vec<(Child, Instant)>,
    give_up: Duration,
}

impl Default for Running {
    fn default() -> Self {
        Running {
            late: Vec::new(),
            give_up: GIVE_UP,
        }
    }
}

impl Running {
    /// A [`Running`] that kills what it holds after `give_up`, not [`GIVE_UP`] (a test's minute is too long).
    #[cfg(test)]
    pub(super) fn giving_up_after(give_up: Duration) -> Running {
        Running {
            late: Vec::new(),
            give_up,
        }
    }

    /// Runs `program` with `args` (empty environment, no input, its output dropped, its errors read) and waits at most
    /// `bound` for it.
    pub(super) fn run_within(&mut self, program: &str, args: &[&str], bound: Duration) -> Waited {
        let mut cmd = doze_os::start::program(program);
        cmd.args(args);
        let what = if args.is_empty() {
            program.to_owned()
        } else {
            format!("{program} {}", args.join(" "))
        };
        self.command_within(cmd, &what, bound)
    }

    /// [`Running::run_within`] for a command made by the caller (`what` names it in a failure).
    pub(super) fn command_within(
        &mut self,
        mut cmd: Command,
        what: &str,
        bound: Duration,
    ) -> Waited {
        self.reap();
        let started = Instant::now();
        let end = started + bound;
        let spawned = cmd
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => return Waited::Exited(Err(format!("{what}: {e}"))),
        };
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Waited::Exited(exited(&mut child, status, what)),
                Ok(None) => {
                    let left = end.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        self.late.push((child, started));
                        return Waited::Late;
                    }
                    std::thread::sleep(left.min(POLL));
                }
                Err(e) => {
                    // Not known to have exited: kept, so it is reaped (or given up on) like a late one.
                    self.late.push((child, started));
                    return Waited::Exited(Err(format!("{what}: {e}")));
                }
            }
        }
    }

    /// Reaps each program left running that has exited since; kills (and reaps) one still running past its give-up.
    pub(super) fn reap(&mut self) {
        let give_up = self.give_up;
        self.late.retain_mut(|(c, started)| match c.try_wait() {
            Ok(None) if started.elapsed() < give_up => true,
            Ok(None) => {
                let _ = c.kill();
                let _ = c.wait();
                false
            }
            // Reaped, or not ours to wait for any more (the kernel says there is no such child).
            Ok(Some(_)) | Err(_) => false,
        });
    }

    /// How many programs are still left running.
    pub(super) fn waiting(&self) -> usize {
        self.late.len()
    }

    /// The process ids of the programs left running.
    #[cfg(test)]
    pub(super) fn pids(&self) -> Vec<u32> {
        self.late.iter().map(|(c, _)| c.id()).collect()
    }
}

/// A program that exited: done, or its status and the first line of what it said on its standard error. The error
/// pipe is read to its end, which is at once: the program has exited, and fixd's programs leave nothing behind that
/// holds it open.
fn exited(child: &mut Child, status: ExitStatus, what: &str) -> Result<(), String> {
    if status.success() {
        return Ok(());
    }
    let mut said = Vec::new();
    if let Some(mut err) = child.stderr.take() {
        use std::io::Read as _;
        let _ = err.read_to_end(&mut said);
    }
    Err(format!(
        "{what}: {status} {}",
        one_line(String::from_utf8_lossy(&said).trim())
    ))
}
