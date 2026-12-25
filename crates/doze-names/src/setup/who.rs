//! Who setup is for: the person running it, also when they ran it under sudo (root's HOME is not theirs, and a daemon
//! pointed at /root/.doze answers the zone from an empty registry: found in the Lima VM, Go commit after 74b4a84).

use crate::Error;
use std::path::PathBuf;

/// The uid and gid the daemon serves: the person running setup, also under sudo (`SUDO_UID`, `SUDO_GID`).
pub fn setup_user() -> Result<(u32, u32), Error> {
    let env = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<u32>().ok());
    who(doze_os::privilege::ids(), env("SUDO_UID"), env("SUDO_GID"))
}

fn who(
    ids: Option<(u32, u32)>,
    sudo_uid: Option<u32>,
    sudo_gid: Option<u32>,
) -> Result<(u32, u32), Error> {
    let (uid, gid) = match ids {
        Some((0, _)) => (sudo_uid.unwrap_or(0), sudo_gid.unwrap_or(0)),
        Some(ids) => ids,
        None => return Err(Error::Setup("no numeric user on this system".into())),
    };
    if uid == 0 {
        return Err(Error::Setup(
            "setup has to know whose services to serve: run it as yourself, not as root".into(),
        ));
    }
    Ok((uid, gid))
}

/// The names folder of the person running setup: `DOZE_HOME` when set, else their own home's `.doze` (under sudo, the
/// home of `SUDO_UID` from the user database), else the shared home.
pub fn setup_home() -> PathBuf {
    setup_home_or(crate::home())
}

/// [`setup_home`] for a program that found its own home as `home` (from `DOZE_HOME`, else from `HOME`): under sudo with
/// no `DOZE_HOME` that is root's or the person's as sudo was set up, and setup is for the person.
pub fn setup_home_or(home: PathBuf) -> PathBuf {
    let said = std::env::var_os(crate::ENV_HOME).is_some_and(|h| !h.is_empty());
    let sudo = std::env::var("SUDO_UID").ok().and_then(|v| v.parse().ok());
    home_for(
        home,
        said,
        (doze_os::privilege::ids(), sudo),
        doze_os::privilege::home_of,
    )
}

fn home_for(
    home: PathBuf,
    said: bool,
    (ids, sudo): (Option<(u32, u32)>, Option<u32>),
    home_of: impl Fn(u32) -> Option<PathBuf>,
) -> PathBuf {
    match (ids, sudo) {
        (Some((0, _)), Some(uid)) if !said => home_of(uid)
            .map(|h| h.join(format!(".{}", crate::SUFFIX)))
            .unwrap_or(home),
        _ => home,
    }
}

/// What this process made in `dir` is the person's setup is for: under sudo it would be root's, and the network daemon,
/// which runs as the person, could not read it. Nothing to do for a process that is not root.
pub fn given_to(user: Option<(u32, u32)>, dir: &std::path::Path) {
    #[cfg(unix)]
    if let Some((uid, gid)) = user
        && doze_os::privilege::is_privileged().unwrap_or(false)
    {
        let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
        for at in files.map(|f| f.path()).chain([dir.to_path_buf()]) {
            let _ = std::os::unix::fs::lchown(at, Some(uid), Some(gid));
        }
    }
    #[cfg(not(unix))]
    let _ = (user, dir);
}

/// Whether the job at `path` starts a daemon older than this build's: it is there, and does not carry `stamp`, the
/// platform's spelling of this build's version. The daemon is the copy setup made, so the job is the version that runs.
pub(crate) fn job_outdated(path: &std::path::Path, stamp: &str) -> bool {
    std::fs::read_to_string(path).is_ok_and(|job| !job.contains(stamp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_sudo_the_home_is_the_persons_unless_it_was_said() {
        let roots = || PathBuf::from("/var/root/.doze");
        let at = |said, ids, sudo| {
            home_for(roots(), said, (ids, sudo), |uid| {
                (uid == 501).then(|| PathBuf::from("/Users/x"))
            })
        };
        let (root, me) = (Some((0, 0)), Some((501, 20)));
        assert_eq!(at(false, root, Some(501)), PathBuf::from("/Users/x/.doze"));
        assert_eq!(at(true, root, Some(501)), roots(), "DOZE_HOME");
        assert_eq!(at(false, root, None), roots(), "root itself");
        assert_eq!(at(false, root, Some(777)), roots(), "nobody known");
        assert_eq!(at(false, me, Some(501)), roots(), "not root");
        assert_eq!(at(false, None, None), roots());
    }

    #[test]
    fn under_sudo_setup_is_for_the_person_who_asked() {
        assert_eq!(who(Some((501, 20)), None, None).unwrap(), (501, 20));
        assert_eq!(
            who(Some((0, 0)), Some(1000), Some(1000)).unwrap(),
            (1000, 1000)
        );
        assert!(
            who(Some((0, 0)), None, None).is_err(),
            "root with no SUDO_UID is refused"
        );
    }
}
