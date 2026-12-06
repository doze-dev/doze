//! How doze stops a valkey that keeps its data: `SHUTDOWN SAVE` over the server's own address, authenticated when it
//! has a password, rather than SIGTERM alone. The server says no when it cannot save (a full disk, a folder it cannot
//! write), so the failure is in the log with valkey's words, and the stop falls back to SIGTERM (which, with
//! `--shutdown-on-sigterm save`, tries to save again) within the same grace. The 2026-11-28 market valkey got SIGTERM,
//! had not saved 8 s later, and was killed with its keys.
//!
//! It runs as the module's own program (`<module> __shutdown-save <address> [<auth file>]`), the stop command of the
//! plan: the engine stays generic, and the password is read from the file only the user can read, never on a command
//! line `ps` shows.

use doze_resp::{Client, Reply};
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

/// The argument that makes the module binary the stop command.
pub(crate) const ARG: &str = "__shutdown-save";

/// How long connecting, authenticating and the shutdown's answer may take in all. The server refuses at once when it
/// cannot save, and closes the connection as it exits once it has saved. A save that takes longer is not cut short: the
/// command gives up waiting, the engine asks with SIGTERM too (a second request a stopping valkey ignores), and the
/// rest of the declared grace is the save's.
const ASK_LIMIT: Duration = Duration::from_secs(5);

/// The stop command's argv for a server at `addr` (`unix:<path>` or `tcp:<host:port>`), its password in `auth`.
pub(crate) fn argv(exe: &Path, addr: &str, auth: Option<&Path>) -> Vec<String> {
    let mut v = vec![exe.to_string_lossy().into_owned(), ARG.into(), addr.into()];
    v.extend(auth.map(|a| a.to_string_lossy().into_owned()));
    v
}

/// The stop command's main: exit 0 once the server has taken the shutdown, 1 (with why on stderr) otherwise.
pub(crate) fn main(args: &[OsString]) -> ExitCode {
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => return fail(&format!("cannot start: {e}")),
    };
    let (Some(addr), auth) = (args.first(), args.get(1)) else {
        return fail("usage: __shutdown-save <unix:path|tcp:host:port> [auth file]");
    };
    let password = match auth.map(std::fs::read_to_string).transpose() {
        Ok(text) => text.as_deref().and_then(password_of),
        Err(e) => return fail(&format!("reading the password file: {e}")),
    };
    let addr = addr.to_string_lossy();
    let asked = rt
        .block_on(async { tokio::time::timeout(ASK_LIMIT, ask(&addr, password.as_deref())).await });
    match asked {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(e)) => fail(&e),
        Err(_) => fail(&format!(
            "no answer to SHUTDOWN SAVE within {}s (it may still be saving)",
            ASK_LIMIT.as_secs()
        )),
    }
}

fn fail(why: &str) -> ExitCode {
    #[allow(clippy::print_stderr)] // the engine logs a stop command's failure with its words
    {
        eprintln!("valkey shutdown: {why}");
    }
    ExitCode::FAILURE
}

async fn ask(addr: &str, password: Option<&str>) -> Result<(), String> {
    let stream = match addr.split_once(':') {
        Some(("unix", p)) => doze_os::net::connect_unix(p).await,
        Some(("tcp", a)) => doze_os::net::connect_tcp(a).await,
        _ => return Err(format!("not an address: {addr}")),
    }
    .map_err(|e| format!("the server is not answering: {e}"))?;
    let mut c = Client::authenticated(stream, password)
        .await
        .map_err(|e| format!("authenticating: {e}"))?;
    match c.call(&["SHUTDOWN", "SAVE"]).await {
        // It saved and exited: the connection closed with it, unanswered.
        Err(e) if closed(&e) => Ok(()),
        Err(e) => Err(format!("asking it to shut down: {e}")),
        Ok(Reply::Error(e)) => Err(format!("the server refused SHUTDOWN SAVE: {e}")),
        Ok(other) => Err(format!("unexpected answer to SHUTDOWN SAVE: {other:?}")),
    }
}

/// Whether `e` is the server closing the connection (as it exits), not a failure to reach it.
fn closed(e: &std::io::Error) -> bool {
    use std::io::ErrorKind::{BrokenPipe, ConnectionReset, UnexpectedEof};
    matches!(e.kind(), UnexpectedEof | ConnectionReset | BrokenPipe)
}

/// The password in the auth file [`crate::plan::auth_conf`] writes (`requirepass "…"`, `\\` and `\"` escaped).
fn password_of(conf: &str) -> Option<String> {
    let quoted = conf
        .lines()
        .find_map(|l| l.strip_prefix("requirepass \""))?
        .strip_suffix('"')?;
    let mut out = String::new();
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        out.push(if c == '\\' { chars.next()? } else { c });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_password_comes_back_out_of_the_file_it_was_written_to() {
        for p in [r#"a"b\c d"#, "cache", "p@ss:/w", r"\\"] {
            assert_eq!(password_of(&crate::plan::auth_conf(p)).as_deref(), Some(p));
        }
        assert_eq!(password_of("# nothing here\n"), None);
    }

    #[test]
    fn the_password_is_never_on_the_command_line() {
        let v = argv(
            Path::new("/m/valkey-plugin"),
            "unix:/s/valkey.sock",
            Some(Path::new("/d/doze-auth.conf")),
        );
        assert_eq!(
            v,
            [
                "/m/valkey-plugin",
                ARG,
                "unix:/s/valkey.sock",
                "/d/doze-auth.conf"
            ]
        );
    }
}
