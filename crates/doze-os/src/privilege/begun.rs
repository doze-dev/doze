//! Whether root's script began. sudo exits 1 for a password it refuses, as a script may that failed halfway: what it exits
//! with says nothing of that. So the script says a word first, on an output of its own.

use std::io::{self, Read as _};
use std::process::{Command, ExitStatus, Stdio};

/// The word.
pub(super) const BEGAN: &str = "doze-root-began";

/// Runs `script` as root by `to_root`: sudo with its arguments, or `env` in a process that is root already. How it ended, and
/// whether it began: when not, nothing was done as root. What it prints goes to stderr.
///
/// # Errors
/// `to_root` could not be started, so nothing was done either.
pub fn run(mut to_root: Command, script: &str) -> io::Result<(ExitStatus, bool)> {
    let script = format!("echo {BEGAN}\nexec >&2\n{}", super::as_root(script));
    let child = to_root.args(["/bin/sh", "-c", &script]);
    let mut child = child.stdout(Stdio::piped()).spawn()?;
    let mut said = Vec::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_end(&mut said);
    }
    Ok((child.wait()?, has_begun(&said)))
}

pub(super) fn has_begun(said: &[u8]) -> bool {
    said.windows(BEGAN.len()).any(|w| w == BEGAN.as_bytes())
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// One that ends as sudo does, and one whose script ends the same way.
    #[test]
    fn a_refused_password_is_told_from_a_script_that_failed() {
        let refuses = || {
            let mut c = Command::new("/bin/sh");
            c.args(["-c", "exit 1", "sudo"]);
            c
        };
        let (ended, began) = run(refuses(), "exit 1").unwrap();
        assert_eq!((ended.code(), began), (Some(1), false));
        let (ended, began) = run(Command::new("/usr/bin/env"), "echo said; exit 1").unwrap();
        assert_eq!((ended.code(), began), (Some(1), true));
        assert!(run(Command::new("/none/sudo"), "true").is_err());
    }
}
