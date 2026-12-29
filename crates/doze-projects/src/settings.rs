//! What the person set for all of this home's projects, the app and the command alike: `<home>/settings.json`. A setting
//! nobody touched is not in it.

use serde_json::{Map, Value};
use std::io;
use std::path::{Path, PathBuf};

/// The file's name in the doze home.
pub const FILE: &str = "settings.json";

/// Whether projects come back after a restart ([`crate::after_restart`]).
pub const AFTER_RESTART: &str = "after_restart";

/// Every setting the file may have.
pub const ALL: [&str; 1] = [AFTER_RESTART];

fn file(home: &Path) -> PathBuf {
    home.join(FILE)
}

fn read(home: &Path) -> io::Result<Map<String, Value>> {
    match std::fs::read(file(home)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(e),
    }
}

/// Whether projects come back after a restart: yes, until somebody says no. In a file that cannot be read somebody may
/// have, so then too it is no.
pub fn after_restart(home: &Path) -> bool {
    read(home).is_ok_and(|all| {
        all.get(AFTER_RESTART)
            .is_none_or(|v| *v == Value::Bool(true))
    })
}

/// Why the file cannot be read, when it is there: every setting is a no then.
pub fn broken(home: &Path) -> Option<String> {
    let e = read(home).err()?;
    Some(format!("{} cannot be read: {e}", file(home).display()))
}

/// Has projects come back after a restart, or not.
///
/// # Errors
/// The file could not be written, or is there and cannot be read: what else it says is not thrown away.
pub fn set_after_restart(home: &Path, on: bool) -> io::Result<()> {
    let mut all = read(home).map_err(|e| {
        let at = file(home);
        io::Error::new(e.kind(), format!("{} cannot be read: {e}", at.display()))
    })?;
    all.insert(AFTER_RESTART.into(), Value::Bool(on));
    let mut text = serde_json::to_vec_pretty(&all).map_err(io::Error::other)?;
    text.push(b'\n');
    doze_os::fs::create_private(home)?;
    crate::write::whole(&file(home), &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_on_until_somebody_says_no() {
        let home = tempfile::tempdir().unwrap();
        assert!(after_restart(home.path()));
        set_after_restart(home.path(), false).unwrap();
        assert!(!after_restart(home.path()));
        set_after_restart(home.path(), true).unwrap();
        assert!(after_restart(home.path()));
    }

    #[test]
    fn what_a_newer_doze_set_is_kept() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(file(home.path()), r#"{"other": [1, 2]}"#).unwrap();
        assert!(after_restart(home.path()));
        set_after_restart(home.path(), false).unwrap();
        let text = std::fs::read_to_string(file(home.path())).unwrap();
        let all: Value = serde_json::from_slice(text.as_bytes()).unwrap();
        assert_eq!(
            all,
            serde_json::json!({"other": [1, 2], "after_restart": false})
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_is_a_no_and_is_not_replaced() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(file(home.path()), "{").unwrap();
        assert!(!after_restart(home.path()));
        assert!(broken(home.path()).unwrap().contains(FILE));
        assert!(set_after_restart(home.path(), true).is_err());
        assert_eq!(std::fs::read(file(home.path())).unwrap(), b"{");
    }
}
