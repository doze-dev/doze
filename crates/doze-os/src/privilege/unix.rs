//! Unix: setgroups, setgid, setuid, in that order (each later call needs the rights the earlier ones still have).
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, OsStr};
use std::io;
use std::path::PathBuf;

pub(super) fn drop_root(uid: u32, gid: u32) -> io::Result<()> {
    let groups = [gid];
    // SAFETY: plain libc calls with a valid pointer and length; they change this process's credentials and touch no
    // memory of ours. Called before any other thread exists (the caller's contract), so no thread keeps root.
    let rc = unsafe { libc::setgroups(1, groups.as_ptr()) };
    check(rc, "setgroups")?;
    set_ids(uid, gid)
}

/// The group and the user, once the supplementary groups are set; checked: root cannot be taken back.
fn set_ids(uid: u32, gid: u32) -> io::Result<()> {
    // SAFETY: a plain libc call that changes this process's credentials and touches no memory of ours. Called before
    // any other thread exists (the callers' contract), so no thread keeps root.
    check(unsafe { libc::setgid(gid) }, "setgid")?;
    // SAFETY: as above.
    check(unsafe { libc::setuid(uid) }, "setuid")?;
    // A process that can become root again has not dropped it.
    // SAFETY: as above; on success this undoes the drop, which is the failure being checked for.
    if unsafe { libc::setuid(0) } == 0 {
        return Err(io::Error::other("drop_root: root could be taken back"));
    }
    Ok(())
}

pub(super) fn ids() -> (u32, u32) {
    (
        rustix::process::getuid().as_raw(),
        rustix::process::getgid().as_raw(),
    )
}

/// The home directory the user database gives `uid`.
pub(super) fn home_of(uid: u32) -> Option<PathBuf> {
    user(uid).map(|u| u.home)
}

/// A user of the user database.
struct User {
    name: CString,
    home: PathBuf,
    gid: u32,
}

fn user(uid: u32) -> Option<User> {
    use std::os::unix::ffi::OsStrExt;
    // SAFETY: a zeroed passwd is a valid value for getpwuid_r to fill (plain integers and null pointers).
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: every pointer is to memory of ours that outlives the call, and the length is the buffer's own; on
    // success pwd's strings point into buf, which is read below while still alive.
    let rc = unsafe {
        libc::getpwuid_r(
            uid,
            &raw mut pwd,
            buf.as_mut_ptr(),
            buf.len(),
            &raw mut found,
        )
    };
    if rc != 0 || found.is_null() || pwd.pw_dir.is_null() || pwd.pw_name.is_null() {
        return None;
    }
    // SAFETY: getpwuid_r succeeded, so pw_dir is a NUL-terminated string inside buf.
    let dir = unsafe { CStr::from_ptr(pwd.pw_dir) };
    // SAFETY: as above, for pw_name.
    let name = unsafe { CStr::from_ptr(pwd.pw_name) };
    let home = PathBuf::from(OsStr::from_bytes(dir.to_bytes()));
    (!home.as_os_str().is_empty()).then(|| User {
        name: name.to_owned(),
        home,
        gid: pwd.pw_gid,
    })
}

/// Who ran sudo, when this process is root because of it: their uid, and the gid sudo gives.
fn asked_by(euid: u32, uid: Option<&str>, gid: Option<&str>) -> Option<(u32, Option<u32>)> {
    let id = |v: Option<&str>| v.and_then(|v| v.parse::<u32>().ok());
    match (euid, id(uid)) {
        (0, Some(uid)) if uid != 0 => Some((uid, id(gid))),
        _ => None,
    }
}

/// [`super::as_person`]. The steps that can fail for want of a user come before anything is given up.
pub(super) fn as_person() -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::process::CommandExt;
    let var = |name: &str| std::env::var(name).ok();
    let euid = rustix::process::geteuid().as_raw();
    let Some((uid, gid)) = asked_by(euid, var("SUDO_UID").as_deref(), var("SUDO_GID").as_deref())
    else {
        return Ok(());
    };
    let person = user(uid)
        .ok_or_else(|| io::Error::other(format!("no user on this machine has the id {uid}")))?;
    let gid = gid.unwrap_or(person.gid);
    // Before root is given up: on Linux a process that changed its user may not read its own /proc/self/exe.
    let program = std::env::current_exe()?;
    #[cfg(target_vendor = "apple")]
    let group = libc::c_int::try_from(gid).map_err(io::Error::other)?;
    #[cfg(not(target_vendor = "apple"))]
    let group = gid;
    // SAFETY: the name is a C string of ours that outlives the call. Called before any other thread exists (the
    // caller's contract), so no thread keeps the groups of root.
    let rc = unsafe { libc::initgroups(person.name.as_ptr(), group) };
    check(rc, "initgroups")?;
    set_ids(uid, gid)?;
    let mut args = std::env::args_os();
    // start:as-is, it takes this process's place, with the files it was started with.
    let mut again = std::process::Command::new(&program);
    if let Some(name) = args.next() {
        again.arg0(name);
    }
    let name = OsStr::from_bytes(person.name.as_bytes());
    again
        .args(args)
        .env("HOME", &person.home)
        .env("USER", name)
        .env("LOGNAME", name);
    for left in [
        "SUDO_UID",
        "SUDO_GID",
        "SUDO_USER",
        "SUDO_COMMAND",
        "SUDO_HOME",
    ] {
        again.env_remove(left);
    }
    // Root's own temporary folder is of no use to them; without the variable the system says theirs.
    let theirs = |dir: &std::ffi::OsString| std::fs::metadata(dir).is_ok_and(|m| m.uid() == uid);
    if !std::env::var_os("TMPDIR").is_some_and(|dir| theirs(&dir)) {
        again.env_remove("TMPDIR");
    }
    let why = again.exec();
    Err(io::Error::new(
        why.kind(),
        format!("{} could not be run as you: {why}", program.display()),
    ))
}

fn check(rc: libc::c_int, what: &str) -> io::Result<()> {
    if rc == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    Err(io::Error::new(e.kind(), format!("drop_root: {what}: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_root_that_sudo_made_is_somebody_else() {
        let by = |euid, uid, gid| asked_by(euid, uid, gid);
        assert_eq!(by(0, Some("501"), Some("20")), Some((501, Some(20))));
        assert_eq!(by(0, Some("501"), None), Some((501, None)));
        assert_eq!(by(0, Some("501"), Some("x")), Some((501, None)));
        for (what, got) in [
            ("root itself", by(0, None, Some("20"))),
            ("root's own sudo", by(0, Some("0"), Some("0"))),
            ("no number", by(0, Some("me"), Some("20"))),
            ("empty", by(0, Some(""), None)),
            ("below nothing", by(0, Some("-1"), None)),
            (
                "a person, whatever is set",
                by(501, Some("502"), Some("20")),
            ),
        ] {
            assert_eq!(got, None, "{what}");
        }
    }

    #[test]
    fn the_user_database_knows_this_user() {
        let (uid, _) = ids();
        if let Some(u) = user(uid) {
            assert!(!u.name.as_bytes().is_empty());
            assert_eq!(home_of(uid), Some(u.home));
        }
        assert!(user(u32::MAX - 7).is_none());
    }
}
