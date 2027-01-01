//! The system's administrator prompt (Go `internal/adminprompt`): a script run as root after the person types an
//! administrator's password into the system's own dialog, never into doze. macOS asks through `osascript` (`do shell
//! script … with administrator privileges`); a Linux desktop through `pkexec` (polkit's dialog). Elsewhere, and on a
//! Linux machine with no display, there is no prompt: the terminal's sudo is the way.
//!
//! The script and the sentence go to `osascript` as arguments to its run handler, never spliced into AppleScript
//! source, so nothing in them needs AppleScript quoting.

use std::process::Command;

/// Why the prompt did not run the script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdminError {
    /// The person closed the prompt.
    Cancelled,
    /// This system has no prompt doze can use.
    Unsupported,
    /// It could not be asked for, or no administrator's password was given: nothing was run.
    NotBegun(String),
    /// It ran and failed; the words are what the script or the prompt said.
    Failed(String),
}

impl std::fmt::Display for AdminError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AdminError::Cancelled => f.write_str("the administrator prompt was cancelled"),
            AdminError::Unsupported => {
                f.write_str("no administrator prompt on this system: run the command in a terminal")
            }
            AdminError::NotBegun(why) | AdminError::Failed(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for AdminError {}

/// The sentence the prompt shows: "doze needs an administrator's password to …".
pub fn prompt(what: &str) -> String {
    let what = what.trim().trim_end_matches('.').trim();
    if what.is_empty() {
        "doze needs an administrator's password to set this machine up.".into()
    } else {
        format!("doze needs an administrator's password to {what}.")
    }
}

/// `s` as one single-quoted shell word.
fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// Whether this system has a prompt doze can use.
pub fn admin_supported() -> bool {
    // Looked for once: on Linux it searches PATH, and the app asks as it draws.
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SUPPORTED.get_or_init(imp::supported)
}

/// Runs `script` as root after the system's prompt. `what` finishes "doze needs an administrator's password to …".
pub fn admin(what: &str, script: &str) -> Result<(), AdminError> {
    crate::guard::real_machine("the administrator prompt");
    if !imp::supported() {
        return Err(AdminError::Unsupported);
    }
    let script = format!("echo {}\n{}", super::begun::BEGAN, super::as_root(script));
    let out = imp::command(what, &script)
        .output()
        .map_err(|e| AdminError::NotBegun(e.to_string()))?;
    if out.status.success() {
        return Ok(());
    }
    let began = super::begun::has_begun(&out.stdout);
    Err(imp::classify(
        out.status.code().filter(|_| !began),
        &String::from_utf8_lossy(&out.stderr),
    ))
}

/// `osascript` asking for the password and running the script as root.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // WHY: the macOS prompt; its test runs everywhere
fn osascript(what: &str, script: &str) -> Command {
    let mut c = crate::start::program("/usr/bin/osascript");
    c.args([
        "-e",
        "on run argv",
        "-e",
        "do shell script (item 1 of argv) with prompt (item 2 of argv) with administrator privileges",
        "-e",
        "end run",
    ])
    .arg(format!("/bin/sh -c {}", quote(script)))
    .arg(prompt(what));
    c
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // WHY: the macOS prompt's words
/// osascript's failure as words: "<pos>: execution error: <message> (<code>)", where -128 is "User canceled.". The code of a
/// script that ran is its exit, and one of the system's own is below zero.
fn classify_osascript(stderr: &str) -> AdminError {
    let msg = stderr.trim();
    if msg.contains("(-128)") {
        return AdminError::Cancelled;
    }
    let code = msg
        .rsplit_once(" (")
        .and_then(|(_, code)| code.strip_suffix(')'));
    let code: Option<i32> = code.and_then(|code| code.parse().ok());
    let began = code.is_some_and(|code| code >= 0);
    let msg = msg.split_once("execution error: ").map_or(msg, |(_, m)| m);
    let msg = match msg.rfind(" (") {
        Some(i) if i > 0 && msg.ends_with(')') => msg.get(..i).unwrap_or(msg),
        _ => msg,
    };
    match (msg, began) {
        ("", _) => AdminError::NotBegun("the administrator prompt failed".into()),
        (msg, true) => AdminError::Failed(msg.to_owned()),
        (msg, false) => AdminError::NotBegun(msg.to_owned()),
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // WHY: the Linux prompt's words
/// pkexec's failure. `refused` is what it exited with, when the script did not begin: 126 when the dialog was dismissed and
/// 127 when authorisation failed.
fn classify_pkexec(refused: Option<i32>, stderr: &str) -> AdminError {
    if matches!(refused, Some(126 | 127)) && !stderr.contains("not found") {
        return AdminError::Cancelled;
    }
    let msg = match stderr.trim() {
        "" => "the administrator prompt failed".to_owned(),
        msg => msg.to_owned(),
    };
    match refused {
        Some(_) => AdminError::NotBegun(msg),
        None => AdminError::Failed(msg),
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::{AdminError, Command};

    pub(super) fn supported() -> bool {
        true
    }

    pub(super) fn command(what: &str, script: &str) -> Command {
        super::osascript(what, script)
    }

    pub(super) fn classify(_code: Option<i32>, stderr: &str) -> AdminError {
        super::classify_osascript(stderr)
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{AdminError, Command};

    pub(super) fn supported() -> bool {
        let display = ["DISPLAY", "WAYLAND_DISPLAY"]
            .iter()
            .any(|v| std::env::var_os(v).is_some_and(|x| !x.is_empty()));
        display && crate::which::which("pkexec").is_some()
    }

    pub(super) fn command(_what: &str, script: &str) -> Command {
        let mut c = crate::start::program("pkexec");
        c.args(["/bin/sh", "-c", script]);
        c
    }

    pub(super) fn classify(refused: Option<i32>, stderr: &str) -> AdminError {
        super::classify_pkexec(refused, stderr)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod imp {
    use super::{AdminError, Command};

    pub(super) fn supported() -> bool {
        false
    }

    pub(super) fn command(_what: &str, _script: &str) -> Command {
        crate::start::program("false")
    }

    pub(super) fn classify(_code: Option<i32>, _stderr: &str) -> AdminError {
        AdminError::Unsupported
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The script reaches the shell byte for byte, whatever quotes and heredocs it holds, and the sentence is its own
    /// argument (Go `TestTheScriptIsPassedAsAnArgumentAndQuotedOnce`). Only `/bin/sh -c printf` runs: no prompt.
    #[cfg(unix)] // WHY: it asks /bin/sh what it saw
    #[test]
    fn the_script_is_an_argument_quoted_once() {
        let script = "set -e\nprintf 'a\\nb'\ncat <<'PLIST'\n<x a=\"1\">it's</x>\nPLIST\necho \"$HOME\" `x` $(y)";
        let c = osascript("route .doze", script);
        let args: Vec<String> = c
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args.last().map(String::as_str),
            Some(prompt("route .doze").as_str())
        );
        assert!(args.iter().rev().skip(2).all(|a| !a.contains("PLIST")));
        let line = &args[args.len() - 2];
        let quoted = line.strip_prefix("/bin/sh -c ").unwrap();
        let out = Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("printf %s {quoted}"))
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), script);
    }

    /// Root's script finds its programs in the system's folders alone, whatever the person put on their `PATH`.
    #[cfg(unix)]
    #[test]
    fn roots_script_does_not_search_the_persons_path() {
        let out = Command::new("/bin/sh")
            .env("PATH", "/tmp/theirs:/usr/bin:/bin")
            .args(["-c", &super::super::as_root("printf %s \"$PATH\"")])
            .output()
            .unwrap();
        let path = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(path.starts_with("/usr/bin:/bin:/usr/sbin:/sbin"), "{path}");
        assert!(!path.contains("theirs"), "{path}");
    }

    #[test]
    fn cancel_and_failure_are_told() {
        assert_eq!(
            classify_osascript("0:120: execution error: User canceled. (-128)\n"),
            AdminError::Cancelled
        );
        assert_eq!(
            classify_osascript("0:149: execution error: launchctl: no such file (5)\n"),
            AdminError::Failed("launchctl: no such file".into())
        );
        let refused = "0:149: execution error: The administrator user name or password was incorrect. (-60007)\n";
        assert!(matches!(
            classify_osascript(refused),
            AdminError::NotBegun(_)
        ));
        assert_eq!(classify_pkexec(Some(126), ""), AdminError::Cancelled);
        assert_eq!(
            classify_pkexec(Some(127), "pkexec: sh: not found"),
            AdminError::NotBegun("pkexec: sh: not found".into())
        );
        // A script that began, whatever it ended with.
        assert_eq!(
            classify_pkexec(None, "no such unit"),
            AdminError::Failed("no such unit".into())
        );
        assert_eq!(
            prompt("route .doze to its resolver."),
            "doze needs an administrator's password to route .doze to its resolver."
        );
    }
}
