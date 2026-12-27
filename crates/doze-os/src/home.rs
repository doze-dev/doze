//! Where doze keeps its state: `DOZE_HOME` if set; else `~/.doze` on macOS and Linux (where the Go doze keeps it) and
//! `%LOCALAPPDATA%\doze` on Windows (per-user, not roamed, readable only by the user by default).
//!
//! Nobody else on the computer reads it: the folder itself is closed to them (0700), which closes all that is in it, so no
//! file in it depends on its own mode. A new one is made so ([`crate::fs::create_private`]); one an older doze made, open
//! to read, is closed when doze starts ([`close`]).

use std::io;
use std::path::{Path, PathBuf};

/// The variable that overrides the doze home directory.
pub const HOME_ENV: &str = "DOZE_HOME";

/// The doze home directory (not created here).
pub fn doze_home() -> io::Result<PathBuf> {
    if let Some(h) = std::env::var_os(HOME_ENV).filter(|h| !h.is_empty()) {
        return Ok(PathBuf::from(h));
    }
    default_home()
}

/// Closes `home` to every other account, if it is doze's own default folder and this user's. Called when the CLI, the app
/// and a daemon start; it costs one look when there is nothing to do, and whatever runs in the home does not notice.
///
/// Left as it is: a home `DOZE_HOME` puts elsewhere, which may be an ordinary folder of the person's; a link in the
/// home's place; another user's folder (`sudo doze`). Says whether it changed the mode.
///
/// # Errors
/// The folder cannot be opened, or its mode not changed. No folder is no error.
pub fn close(home: &Path) -> io::Result<bool> {
    if default_home().ok().as_deref() != Some(home) || crate::guard::is_kept(home) {
        return Ok(false);
    }
    close_dir(home)
}

#[cfg(unix)]
fn close_dir(dir: &Path) -> io::Result<bool> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(dir);
    let dir = match opened {
        Ok(dir) => dir,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        // A link in its place: Linux and macOS say so in different words.
        Err(e) if matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENOTDIR)) => {
            return Ok(false);
        }
        Err(e) => return Err(e),
    };
    let meta = dir.metadata()?;
    let mode = meta.mode() & 0o7777;
    if mode & 0o077 == 0 || meta.uid() != rustix::process::geteuid().as_raw() {
        return Ok(false);
    }
    dir.set_permissions(std::fs::Permissions::from_mode(mode & 0o7700))?;
    Ok(true)
}

/// A profile's folders are its user's alone on Windows, unless the person opened them.
#[cfg(not(unix))]
fn close_dir(_: &Path) -> io::Result<bool> {
    Ok(false)
}

#[cfg(unix)]
fn default_home() -> io::Result<PathBuf> {
    std::env::home_dir()
        .map(|h| h.join(".doze"))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "no home directory: set HOME or DOZE_HOME",
            )
        })
}

#[cfg(windows)]
fn default_home() -> io::Result<PathBuf> {
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|l| !l.is_empty()) {
        return Ok(PathBuf::from(local).join("doze"));
    }
    std::env::home_dir()
        .map(|h| h.join("AppData").join("Local").join("doze"))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "no LOCALAPPDATA or profile: set DOZE_HOME",
            )
        })
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dz-home-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn set(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn mode(path: &Path) -> u32 {
        std::fs::symlink_metadata(path)
            .unwrap()
            .permissions()
            .mode()
            & 0o7777
    }

    #[test]
    fn an_open_home_is_closed_once_and_what_is_in_it_stays() {
        let home = dir("open");
        std::fs::write(home.join("file"), "x").unwrap();
        set(&home.join("file"), 0o644);
        set(&home, 0o755);
        assert!(close_dir(&home).unwrap());
        assert_eq!((mode(&home), mode(&home.join("file"))), (0o700, 0o644));
        assert!(!close_dir(&home).unwrap(), "nothing to do the second time");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_link_is_not_followed_and_no_folder_is_no_error() {
        let real = dir("real");
        set(&real, 0o755);
        let link = real.with_extension("link");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(!close_dir(&link).unwrap());
        assert_eq!(mode(&real), 0o755);
        assert!(!close_dir(&real.join("none")).unwrap());
        std::fs::remove_file(&link).unwrap();
        std::fs::remove_dir_all(&real).unwrap();
    }

    #[test]
    fn a_home_elsewhere_is_the_persons_folder() {
        let home = dir("elsewhere");
        set(&home, 0o755);
        assert!(!close(&home).unwrap());
        assert_eq!(mode(&home), 0o755);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn what_is_made_on_the_way_is_private_and_what_was_there_is_not_touched() {
        let person = dir("made");
        set(&person, 0o755);
        crate::fs::create_private(&person.join("home/a/b")).unwrap();
        for made in ["home", "home/a", "home/a/b"] {
            assert_eq!(mode(&person.join(made)), 0o700, "{made}");
        }
        assert_eq!(mode(&person), 0o755);
        std::fs::remove_dir_all(&person).unwrap();
    }
}
