//! Asking the login shell: which shell (the user database, then `SHELL`), and its environment, printed between two
//! marks so whatever its startup files print around them (a banner, a fortune, a warning) is ignored.

use super::Why;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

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
                let id = timed(Command::new("/usr/bin/id").arg("-un"), LOOKUP_LIMIT, |_| {
                    false
                })
                .ok()?;
                Some(String::from_utf8_lossy(&id).trim().to_owned())
            })?;
        let mut c = Command::new("/usr/bin/dscl");
        c.args([".", "-read", &format!("/Users/{name}"), "UserShell"]);
        timed(&mut c, LOOKUP_LIMIT, |_| false).ok()?
    } else {
        let mut c = Command::new("getent");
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
        .collect())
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
    let mut cmd = Command::new(shell);
    cmd.args(args(shell, &script(&mark)))
        .env(super::RESOLVING_ENV, "1");
    let done = |b: &[u8]| String::from_utf8_lossy(b).matches(mark.as_str()).count() >= 2;
    let out = timed(&mut cmd, limit, done)?;
    parse(&out, &mark)
}

/// Runs `cmd` in its own process group, its output read until it ends or `done` says enough came; the group is killed
/// when it is still there at `limit` (a startup file that waits, or a program it left running).
fn timed(cmd: &mut Command, limit: Duration, done: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>, Why> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(cmd, 0);
    let mut child = cmd.spawn().map_err(|e| Why::Start(e.to_string()))?;
    let pid = child.id();
    let deadline = Instant::now() + limit;
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    if let Some(mut out) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n @ 1..) = out.read(&mut buf) {
                if tx.send(buf.get(..n).unwrap_or_default().to_vec()).is_err() {
                    break;
                }
            }
        });
    }
    let mut got = Vec::new();
    let answered = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(chunk) => {
                got.extend(chunk);
                if done(&got) {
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
    if matches!(child.try_wait(), Ok(None)) {
        let _ = crate::process::kill_recorded(pid);
        let _ = child.wait();
    }
    if answered {
        Ok(got)
    } else {
        Err(Why::Slow(limit))
    }
}
