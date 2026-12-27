//! Which programs use the names of a home, kept after they stopped: `<home>/names-users/<owner>` holds the path of the
//! program that last claimed a name as `owner`. The registry says it only while the program runs (`peek.rs`), and where a
//! program is installed cannot be guessed for every way there is. `dzc uninstall` reads it before it takes the setup
//! away (doze-doctor's `others.rs`). A program that is gone from its path is no user.
//!
//! The containers engine and the network daemon are not recorded: they are what the setup belongs to.

use doze_order::Order;
use std::path::{Path, PathBuf};

/// The folder in the doze home.
pub const USERS_DIR: &str = "names-users";

/// Who is not a user of the names' setup: the containers engine, the network daemon, `dzc`.
pub const NOT_USERS: [&str; 3] = ["doze-containers", "doze-netd", "dzc"];

/// Who uses the names when their records cannot be listed.
const UNTOLD: &str = "a program that cannot be told";

/// Records that this program claims names as `owner` in `home`. Best effort, and written only when it says something
/// new.
pub(crate) fn note(home: &Path, owner: &str) {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
    if NOT_USERS.contains(&owner) || owner.is_empty() || !owner.chars().all(plain) {
        return;
    }
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let (dir, text) = (home.join(USERS_DIR), program.to_string_lossy().into_owned());
    let at = dir.join(owner);
    if std::fs::read_to_string(&at).is_ok_and(|was| was == text) {
        return;
    }
    let _ = doze_os::fs::create_private(&dir).and_then(|()| std::fs::write(&at, text));
}

/// The programs that used the names in `home` and are still installed where they were: who, and where. A record that cannot
/// be read is of a user too, for it does not say that there is none: its place is then the record's own.
#[must_use]
pub fn installed(home: &Path) -> Vec<(String, PathBuf)> {
    let dir = home.join(USERS_DIR);
    let all = match std::fs::read_dir(&dir) {
        Ok(all) => all,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(_) => return vec![(UNTOLD.to_owned(), dir)],
    };
    let mut out: Vec<(String, PathBuf)> = all
        .filter_map(|e| {
            let Ok(e) = e else {
                return Some((UNTOLD.to_owned(), dir.clone()));
            };
            let who = e.file_name().to_string_lossy().into_owned();
            if who == doze_os::fs::FINDER {
                return None;
            }
            match std::fs::read_to_string(e.path()) {
                Ok(text) => {
                    let program = PathBuf::from(text);
                    program.is_file().then_some((who, program))
                }
                Err(_) => Some((who, e.path())),
            }
        })
        .collect();
    out.order();
    out
}

/// A `dzc` of its own in one of `bins`: a user of the engine and of the names whatever else goes. The engine's own, which
/// its installer links into `/usr/local/bin` and its package keeps in `/usr/libexec`, goes with the engine and is none.
/// `usr` is the machine's `/usr`.
#[must_use]
pub fn standalone_dzc(bins: &[PathBuf], usr: &Path) -> Option<PathBuf> {
    bins.iter()
        .map(|dir| dir.join("dzc"))
        .find(|at| at.is_file() && !of_the_engine(at, usr))
}

/// Whether the program `at`, wherever links lead, is one of the engine's own.
#[must_use]
pub fn of_the_engine(at: &Path, usr: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    real(at).is_some_and(|to| {
        ["local/lib/doze-containers", "libexec/doze-containers"]
            .iter()
            .filter_map(|lib| real(&usr.join(lib)))
            .any(|lib| to.starts_with(lib))
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{Name, Registry};

    #[cfg(unix)]
    #[test]
    fn the_engines_own_dzc_is_no_user_and_any_other_is() {
        let root = crate::registry::tests::home();
        let (usr, bin) = (root.join("usr"), root.join("usr/local/bin"));
        std::fs::create_dir_all(&bin).unwrap();
        let bins = [bin.clone()];
        for lib in ["local/lib/doze-containers", "libexec/doze-containers"] {
            let engines = usr.join(lib).join("dzc");
            std::fs::create_dir_all(engines.parent().unwrap()).unwrap();
            std::fs::write(&engines, "").unwrap();
            std::os::unix::fs::symlink(&engines, bin.join("dzc")).unwrap();
            assert_eq!(standalone_dzc(&bins, &usr), None, "{lib}");
            std::fs::remove_file(bin.join("dzc")).unwrap();
        }
        std::fs::write(bin.join("dzc"), "").unwrap();
        assert_eq!(standalone_dzc(&bins, &usr), Some(bin.join("dzc")));
    }

    #[test]
    fn a_program_is_remembered_after_it_stopped_and_until_it_is_removed() {
        let home = crate::registry::tests::home();
        for owner in ["doze", "doze-kafka", "doze-containers"] {
            let reg = Registry::open(&home, owner);
            let lease = reg.claim(&Name::qualified(owner, "shop")).unwrap();
            lease.release().unwrap();
        }
        let me = std::env::current_exe().unwrap();
        let both = vec![
            ("doze".to_owned(), me.clone()),
            ("doze-kafka".to_owned(), me),
        ];
        assert_eq!(installed(&home), both, "the engine is not one");
        std::fs::write(home.join(USERS_DIR).join("doze"), "/nowhere/doze").unwrap();
        assert_eq!(installed(&home).len(), 1);
        // What the Finder leaves is binary, so it does not read as a path.
        std::fs::write(
            home.join(USERS_DIR).join(doze_os::fs::FINDER),
            b"\0\0\0\x01Bud1\xff",
        )
        .unwrap();
        assert_eq!(installed(&home).len(), 1);
        #[cfg(feature = "serve")]
        assert!(NOT_USERS.contains(&crate::prefer::NETD_OWNER));
        note(&home, "../odd");
        assert!(!home.join("odd").exists());
    }
}
