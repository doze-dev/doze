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

/// The programs that used the names in `home` and are still installed where they were: who, and where.
#[must_use]
pub fn installed(home: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(home.join(USERS_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let program = PathBuf::from(std::fs::read_to_string(e.path()).ok()?);
            let who = e.file_name().to_string_lossy().into_owned();
            program.is_file().then_some((who, program))
        })
        .collect();
    out.order();
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{Name, Registry};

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
        #[cfg(feature = "serve")]
        assert!(NOT_USERS.contains(&crate::prefer::NETD_OWNER));
        note(&home, "../odd");
        assert!(!home.join("odd").exists());
    }
}
