//! Asking the login shell: which shell (the user database, then `SHELL`), and its environment, printed between two
//! marks so whatever its startup files print around them (a banner, a fortune, a warning) is ignored.

use super::Why;
use crate::answer::{self, Unsaid};
use doze_order::Keyed;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// How long the user database has to say which shell is the person's.
const LOOKUP_LIMIT: Duration = Duration::from_secs(1);

/// The person's login shell: the user database's (`dscl` on macOS, `getent passwd` elsewhere), else `SHELL`, else the
/// system's default (zsh on macOS, sh elsewhere).
pub fn login_shell() -> PathBuf {
    from_database()
        .or_else(|| {
            std::env::var_os("SHELL")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
        })
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "/bin/zsh".into()
            } else {
                "/bin/sh".into()
            }
        })
}

fn from_database() -> Option<PathBuf> {
    if cfg!(windows) {
        return None;
    }
    let out = if cfg!(target_os = "macos") {
        let name = std::env::var("USER")
            .or_else(|_| std::env::var("LOGNAME"))
            .ok()
            .filter(|n| !n.is_empty())
            .or_else(|| {
                let id = timed(
                    crate::start::program("/usr/bin/id").arg("-un"),
                    LOOKUP_LIMIT,
                    |_| false,
                )
                .ok()?;
                Some(String::from_utf8_lossy(&id).trim().to_owned())
            })?;
        let mut c = crate::start::program("/usr/bin/dscl");
        c.args([".", "-read", &format!("/Users/{name}"), "UserShell"]);
        timed(&mut c, LOOKUP_LIMIT, |_| false).ok()?
    } else {
        let mut c = crate::start::program("getent");
        c.args(["passwd", &crate::process::uid().to_string()]);
        timed(&mut c, LOOKUP_LIMIT, |_| false).ok()?
    };
    shell_of(&String::from_utf8_lossy(&out))
}

/// The shell in `dscl`'s `UserShell: /bin/zsh` or a passwd line's last field.
pub(crate) fn shell_of(out: &str) -> Option<PathBuf> {
    let line = out.lines().find(|l| !l.trim().is_empty())?.trim();
    let shell = match line.strip_prefix("UserShell:") {
        Some(s) => s.trim(),
        None if line.matches(':').count() >= 6 => line.rsplit(':').next()?.trim(),
        None => return None,
    };
    (shell.starts_with('/')).then(|| PathBuf::from(shell))
}

/// The arguments that make `shell` a login shell that reads the person's startup files and runs `script`: csh and
/// tcsh read theirs for `-c` alone; every other shell (zsh, bash, fish, ksh, sh, nu) takes `-l -i -c`.
pub(crate) fn args(shell: &Path, script: &str) -> Vec<String> {
    let name = shell
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut out: Vec<String> = match name.trim_start_matches('-') {
        "csh" | "tcsh" => vec!["-c".into()],
        _ => vec!["-l".into(), "-i".into(), "-c".into()],
    };
    out.push(script.into());
    out
}

/// The command, the same in every shell named above: the mark, the environment (NUL-separated), the mark.
pub(crate) fn script(mark: &str) -> String {
    format!("printf '%s' '{mark}'; /usr/bin/env -0; printf '%s' '{mark}'")
}

/// The environment between the first two marks in `out`.
pub(crate) fn parse(out: &[u8], mark: &str) -> Result<BTreeMap<String, String>, Why> {
    let text = String::from_utf8_lossy(out);
    let (_, rest) = text.split_once(mark).ok_or(Why::NoAnswer)?;
    let (env, _) = rest.split_once(mark).ok_or(Why::NoAnswer)?;
    Ok(env
        .split('\0')
        .filter_map(|kv| kv.split_once('='))
        .filter(|(k, _)| !k.is_empty() && !k.contains('\n'))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .keyed())
}

/// Asks `shell` for its environment within `limit`, with no terminal and nothing on its input.
pub fn ask(shell: &Path, limit: Duration) -> Result<BTreeMap<String, String>, Why> {
    if cfg!(windows) {
        return Err(Why::Start("Windows has no login shell to ask".into()));
    }
    let mark = format!(
        "__doze_env_{}_{}__",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos())
    );
    let mut cmd = crate::start::program(shell);
    cmd.args(args(shell, &script(&mark)))
        .env(super::RESOLVING_ENV, "1");
    let done = |b: &[u8]| String::from_utf8_lossy(b).matches(mark.as_str()).count() >= 2;
    let out = timed(&mut cmd, limit, done)?;
    parse(&out, &mark)
}

/// What `cmd` prints ([`answer::until`]).
fn timed(cmd: &mut Command, limit: Duration, done: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>, Why> {
    answer::until(cmd, limit, done)
        .map(|said| said.out)
        .map_err(|unsaid| match unsaid {
            Unsaid::Start(e) => Why::Start(e),
            Unsaid::Slow(limit) => Why::Slow(limit),
        })
}
