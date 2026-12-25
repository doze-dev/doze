//! Asking doze's repair helper ([`crate::fixd`]) to do one of its verbs: one JSON line out, one back, over its unix
//! socket, with a deadline. Any doze program may ask (the CLI after `doze trust` and in `doze doctor`, the stack's
//! daemon while it settles); fixd decides.

use crate::fixd::{Reply, SOCKET, Verb};
use std::path::Path;
use std::time::Duration;

/// How long an ask may wait for fixd's answer. A reload takes milliseconds; launchd starts fixd on the connection
/// (well under a second, with its job's `ThrottleInterval` of 1 s; launchd's default 10 s once held a start back past
/// the 3 s this used to be).
pub const TIMEOUT: Duration = Duration::from_secs(5);

/// How an ask ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// fixd did it.
    Done(Reply),
    /// fixd said no (its gate, its rate limit, or the verb failed): the reply says why.
    Refused(Reply),
    /// There is no fixd here: a machine set up before it existed (`doze doctor --fix` installs it), or not macOS.
    NotInstalled,
    /// The socket is there and the ask did not finish: what went wrong.
    Failed(String),
}

impl Asked {
    /// Whether fixd did it, or did it moments ago (its rate limit's refusal: the same work was just done).
    pub fn done_or_recent(&self) -> bool {
        match self {
            Asked::Done(_) => true,
            Asked::Refused(r) => r.refused.as_deref() == Some("rate"),
            _ => false,
        }
    }
}

/// The hint for a machine with no fixd: once, and it is done without a password from then on.
pub const INSTALL_HINT: &str = "doze doctor --fix (one password) installs doze's repair helper, which makes this repair without asking";

/// Asks the real fixd. A test must never get here: it would change the machine.
pub fn ask(verb: Verb) -> Asked {
    doze_os::guard::real_machine("ask doze's repair helper (fixd) to change the machine");
    ask_at(Path::new(SOCKET), verb, TIMEOUT)
}

/// Asks the fixd listening at `socket`.
pub fn ask_at(socket: &Path, verb: Verb, timeout: Duration) -> Asked {
    imp::ask_line_at(socket, &verb.request(), timeout)
}

/// Sends the real fixd `line` as it is (a newline added when it has none), for the machine check's refusal steps
/// (`doze __fixd-ask --line`): the same client as every other ask. A test must never get here.
pub fn ask_line(line: &str) -> Asked {
    doze_os::guard::real_machine("ask doze's repair helper (fixd) to change the machine");
    let mut line = line.to_owned();
    if !line.ends_with('\n') {
        line.push('\n');
    }
    imp::ask_line_at(Path::new(SOCKET), &line, TIMEOUT)
}

/// The hidden `doze __fixd-ask` command's argument (kept out of help): `doze __fixd-ask <verb>` asks fixd as doze
/// does and prints its reply line; `doze __fixd-ask --line '<json>'` sends a line as it is. Exit 0 when fixd did it,
/// 1 when it said no, 2 when there was no answer. For tools/machine-test/fixd-check.sh.
pub const ASK_ARG: &str = "__fixd-ask";

/// [`ASK_ARG`]'s work: what to print, and the exit code.
pub fn ask_command(args: &[String]) -> (String, u8) {
    let asked = match args {
        [flag, line] if flag == "--line" => ask_line(line),
        [word] if !word.starts_with('-') => match Verb::from_word(word) {
            Some(v) => ask(v),
            None => {
                return (
                    format!("no such verb {word:?} (reload, zone-route, kick-netd)"),
                    2,
                );
            }
        },
        _ => return (format!("usage: doze {ASK_ARG} <verb> | --line '<json>'"), 2),
    };
    match asked {
        Asked::Done(r) => (r.line().trim_end().to_owned(), 0),
        Asked::Refused(r) => (r.line().trim_end().to_owned(), 1),
        Asked::NotInstalled => ("no repair helper here (not installed)".into(), 2),
        Asked::Failed(e) => (format!("fixd could not be asked: {e}"), 2),
    }
}

#[cfg(unix)]
mod imp {
    use super::{Asked, Reply};
    use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
    use std::os::unix::net::UnixStream;
    use std::path::Path;
    use std::time::Duration;

    /// The longest reply read.
    const MAX_REPLY: u64 = 4096;

    pub(super) fn ask_line_at(socket: &Path, request: &str, timeout: Duration) -> Asked {
        let mut s = match UnixStream::connect(socket) {
            Ok(s) => s,
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::NotFound
                        | ErrorKind::ConnectionRefused
                        | ErrorKind::PermissionDenied
                ) =>
            {
                // Missing, nothing behind it (the job is not loaded), or not this user's: there is no fixd for us.
                return Asked::NotInstalled;
            }
            Err(e) => return Asked::Failed(format!("{}: {e}", socket.display())),
        };
        let _ = s.set_read_timeout(Some(timeout));
        let _ = s.set_write_timeout(Some(timeout));
        if let Err(e) = s.write_all(request.as_bytes()) {
            return Asked::Failed(format!("sending the request: {e}"));
        }
        let mut line = String::new();
        if let Err(e) = BufReader::new((&s).take(MAX_REPLY)).read_line(&mut line) {
            // macOS gives EAGAIN (os error 35) when the read times out.
            if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) {
                return Asked::Failed(format!(
                    "fixd did not answer within {:.1} s",
                    timeout.as_secs_f32()
                ));
            }
            return Asked::Failed(format!("reading the reply: {e}"));
        }
        match serde_json::from_slice::<Reply>(line.trim_end().as_bytes()) {
            Ok(r) if r.ok => Asked::Done(r),
            Ok(r) => Asked::Refused(r),
            Err(_) if line.is_empty() => {
                Asked::Failed("fixd closed the connection without a reply".into())
            }
            Err(e) => Asked::Failed(format!("an unreadable reply ({e})")),
        }
    }
}

#[cfg(not(unix))]
mod imp {
    use super::Asked;
    use std::path::Path;
    use std::time::Duration;

    pub(super) fn ask_line_at(_: &Path, _: &str, _: Duration) -> Asked {
        Asked::NotInstalled
    }
}
