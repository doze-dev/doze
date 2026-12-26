//! What happened to an authority, and which homes on this machine have one.
//!
//! `<ca dir>/history` gets a line each time the authority is made, rotated or removed: when, by which program and
//! command, its pid and its parent's. A root that appears unexpectedly (one did on 2026-11-28 at 15:01:28, cause
//! unknown) then says what made it; `doze doctor -v` shows the last lines. Removal keeps the file.
//!
//! `<the person's ~/.doze>/homes` lists the other doze homes (`DOZE_HOME`) that made or loaded an authority, so the
//! roots they use are never taken for a leftover of a home that is gone ([`crate::trust_store::orphaned_roots`]). It is
//! kept outside `ca/`, so removing an authority never forgets the other homes.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The history file in an authority's folder.
pub const HISTORY: &str = "history";
const HOMES: &str = "homes";

/// One line of history: `<UTC time> <event> pid=<pid> ppid=<ppid> by <argv0> <subcommand> <detail>`.
pub fn line(event: &str, detail: &str, now: SystemTime) -> String {
    let mut args = std::env::args();
    let program = args
        .next()
        .map(|a| {
            Path::new(&a)
                .file_name()
                .map_or(a.clone(), |n| n.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    let sub = args.next().unwrap_or_default();
    let by = format!("{program} {sub}");
    let mut out = format!(
        "{} {event} pid={} ppid={} by {}",
        utc(now),
        std::process::id(),
        parent_id(),
        by.trim()
    );
    if !detail.is_empty() {
        out.push(' ');
        out.push_str(detail);
    }
    out
}

#[cfg(unix)]
fn parent_id() -> u32 {
    std::os::unix::process::parent_id()
}

#[cfg(not(unix))]
fn parent_id() -> u32 {
    0
}

/// `t` as `YYYY-MM-DDTHH:MM:SSZ`.
fn utc(t: SystemTime) -> String {
    match x509_cert::der::DateTime::from_system_time(t) {
        Ok(d) => format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
            d.year(),
            d.month(),
            d.day(),
            d.hour(),
            d.minutes(),
            d.seconds()
        ),
        Err(_) => "unknown-time".into(),
    }
}

/// Appends an event to the authority's history; a failure to write it never stops what it records.
pub fn record(dir: &Path, event: &str, detail: &str) {
    doze_os::guard::real_home_write(dir, "write the certificate authority's history");
    let _ = std::fs::create_dir_all(dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(HISTORY))
    {
        let _ = writeln!(f, "{}", line(event, detail, SystemTime::now()));
    }
}

/// The last `n` lines of an authority's history.
pub fn last(dir: &Path, n: usize) -> Vec<String> {
    let text = std::fs::read_to_string(dir.join(HISTORY)).unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines
        .iter()
        .skip(lines.len().saturating_sub(n))
        .map(|l| (*l).to_owned())
        .collect()
}

/// Removes an authority's files, all but its history, and records why. Given back: what is not doze's there and stays
/// ([`crate::ca_files`]).
///
/// # Errors
/// When a file there cannot be removed.
pub fn remove_keeping_history(dir: &Path, why: &str) -> std::io::Result<Vec<PathBuf>> {
    doze_os::guard::real_home_write(dir, "delete the certificate authority");
    if let Err(e) = std::fs::read_dir(dir) {
        return if e.kind() == std::io::ErrorKind::NotFound {
            Ok(Vec::new())
        } else {
            Err(e)
        };
    }
    let history = dir.join(HISTORY);
    let mut went = doze_os::fs::remove(dir, &|at| match at == history {
        true => doze_os::fs::Whose::Theirs,
        false => crate::ca_files::whose(dir, at),
    });
    if let Some((_, e)) = went.left.pop() {
        return Err(e);
    }
    went.theirs.retain(|at| *at != history);
    record(dir, "remove", why);
    Ok(went.theirs)
}

/// The other homes recorded under the person's own home, each once.
pub fn known_homes(default_home: &Path) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(default_home.join(HOMES)).unwrap_or_default();
    let mut out: Vec<PathBuf> = Vec::new();
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let p = PathBuf::from(l);
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// Records `home` (one whose authority was just made or loaded) under the person's own home, when it is another one.
pub(crate) fn remember_home(home: &Path) {
    if let Some(default) = person_home() {
        remember_home_in(&default, home);
    }
}

/// `remember_home`, with the person's home given. Under a test only into a temporary folder: a test's person is the
/// real one, whose home no test may write.
pub fn remember_home_in(default_home: &Path, home: &Path) {
    if home == default_home || known_homes(default_home).iter().any(|h| h == home) {
        return;
    }
    if doze_os::guard::under_test() && !in_temp(default_home) {
        return;
    }
    doze_os::guard::real_home_write(default_home, "record a doze home");
    let _ = std::fs::create_dir_all(default_home);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(default_home.join(HOMES))
    {
        let _ = writeln!(f, "{}", home.display());
    }
}

fn in_temp(p: &Path) -> bool {
    let tmp = std::env::temp_dir();
    let canon = |q: &Path| std::fs::canonicalize(q).unwrap_or_else(|_| q.to_path_buf());
    let parent = p.parent().unwrap_or(p);
    p.starts_with(&tmp) || canon(parent).starts_with(canon(&tmp))
}

/// The person's own doze home, `~/.doze`, whatever `DOZE_HOME` and `HOME` say: from the user database for the person
/// running this (under sudo, `SUDO_UID`'s), so a run as root with `HOME=/var/root` still finds it. Where there are
/// no numeric users (Windows), the profile folder.
pub fn person_home() -> Option<PathBuf> {
    let uid = match doze_os::privilege::ids() {
        Some((0, _)) => std::env::var("SUDO_UID").ok()?.parse().ok()?,
        Some((uid, _)) => uid,
        None => return std::env::home_dir().map(|h| h.join(".doze")),
    };
    doze_os::privilege::home_of(uid).map(|h| h.join(".doze"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_survives_removal_and_says_who() {
        let d = tempfile_dir();
        let ca = d.join("ca");
        let fp = crate::ca::Ca::load_or_create(&ca).unwrap().fingerprint();
        // A key of the person's own in the folder stays, and is said.
        let own = ca.join("my-company.key");
        std::fs::write(&own, "mine").unwrap();
        let stays = remove_keeping_history(&ca, "doze trust --remove").unwrap();
        assert_eq!(stays, std::slice::from_ref(&own));
        assert!(!ca.join("root.crt").exists() && !ca.join("root.key").exists());
        assert!(own.is_file());
        let lines = last(&ca, 5);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(
            lines[0].contains(" create pid=") && lines[0].contains(&fp),
            "{lines:?}"
        );
        assert!(
            lines[1].contains(" remove ") && lines[1].contains("ppid="),
            "{lines:?}"
        );
        assert_eq!(last(&ca, 1), lines[1..]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn homes_are_recorded_once_and_never_the_default() {
        let d = tempfile_dir();
        let default = d.join("default");
        remember_home_in(&default, &default);
        assert!(known_homes(&default).is_empty());
        remember_home_in(&default, &d.join("other"));
        remember_home_in(&default, &d.join("other"));
        assert_eq!(known_homes(&default), [d.join("other")]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_time_is_utc_seconds() {
        let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_795_000_000);
        assert_eq!(utc(t), "2026-11-18T11:06:40Z");
    }

    fn tempfile_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "doze-ca-history-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
