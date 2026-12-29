//! What the login item (`doze_os::after_restart`) did last, in `<home>/after-restart.json`: in which start of the computer it
//! ran, which doze it was, and what went wrong with the person's shell. When projects are due and it did not run in this
//! start, something keeps it from running, and doze says so.

use crate::after_restart::Ended;
use crate::record::Project;
use doze_os::after_restart::{Item, did_not_run};
use serde_json::{Map, Value};
use std::io;
use std::path::{Path, PathBuf};

/// The file's name in the doze home.
pub const FILE: &str = "after-restart.json";

/// Every key it may have.
pub const ALL: [&str; 5] = ["boot", "program", "version", "shell", "failed"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AtLogin {
    /// The start of the computer in which it ran; empty when it never did.
    pub boot: String,
    /// The doze that the login item runs, by its path, and its version when it was last seen.
    pub program: String,
    pub version: String,
    /// Why the projects did not get the environment of the person's login shell; empty when they did. It never has a value of
    /// that environment.
    pub shell: String,
    /// Why it could not go through the projects; empty when it did.
    pub failed: String,
}

/// What is on record; nothing when that cannot be read.
pub fn load(home: &Path) -> AtLogin {
    let all: Map<String, Value> = std::fs::read(home.join(FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let text = |key: &str| {
        let value = all.get(key).and_then(Value::as_str);
        value.unwrap_or_default().to_owned()
    };
    AtLogin {
        boot: text("boot"),
        program: text("program"),
        version: text("version"),
        shell: text("shell"),
        failed: text("failed"),
    }
}

/// Writes it whole.
///
/// # Errors
/// It could not be written.
pub fn save(home: &Path, now: &AtLogin) -> io::Result<()> {
    let values = [
        &now.boot,
        &now.program,
        &now.version,
        &now.shell,
        &now.failed,
    ];
    let all: Map<String, Value> = ALL
        .iter()
        .zip(values)
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| ((*k).to_owned(), Value::String(v.clone())))
        .collect();
    let mut text = serde_json::to_vec_pretty(&all).map_err(io::Error::other)?;
    text.push(b'\n');
    doze_os::fs::create_private(home)?;
    crate::write::whole(&file(home), &text)
}

/// Why `p`, which ran until a restart, is still down in the start `boot` of the computer: nothing looked at it, for the login
/// item (`there`) did not run, or could not go on. `None`: it is not to come back, or was looked at.
pub fn missed(
    home: &Path,
    p: &Project,
    (boot, ended): (Option<&str>, Ended),
    there: impl FnOnce() -> Vec<Item>,
) -> Option<String> {
    let due = p.is_missed(boot, ended) && crate::settings::after_restart(home);
    let last = due.then(|| load(home))?;
    if boot != Some(last.boot.as_str()) {
        return Some(did_not_run(&there()));
    }
    (!last.failed.is_empty()).then(|| {
        format!(
            "doze's login item could not go on: {} · doze up starts it",
            last.failed
        )
    })
}

fn file(home: &Path) -> PathBuf {
    home.join(FILE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_is_missed_until_the_item_ran_in_this_start_of_the_computer() {
        let home = tempfile::tempdir().unwrap();
        let mut p = Project::fresh(Path::new("p"));
        p.came_up(time::OffsetDateTime::UNIX_EPOCH, Some("b-1".into()));
        let missed = |boot| missed(home.path(), &p, (Some(boot), Ended::Killed), Vec::new);
        assert_eq!(missed("b-1"), None);
        assert!(missed("b-2").unwrap().contains("login item"));
        let ran = AtLogin {
            boot: "b-2".into(),
            ..AtLogin::default()
        };
        save(home.path(), &ran).unwrap();
        assert_eq!(missed("b-2"), None);
        let failed = AtLogin {
            failed: "no room".into(),
            ..ran
        };
        save(home.path(), &failed).unwrap();
        assert!(missed("b-2").unwrap().contains("could not go on: no room"));
        crate::settings::set_after_restart(home.path(), false).unwrap();
        assert_eq!(missed("b-3"), None);
    }

    #[test]
    fn it_is_read_as_it_was_written_and_nothing_when_it_is_no_record() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(load(home.path()), AtLogin::default());
        let now = AtLogin {
            boot: "b-1".into(),
            program: "/usr/local/bin/doze".into(),
            version: "0.4.0".into(),
            shell: String::new(),
            failed: "why".into(),
        };
        save(home.path(), &now).unwrap();
        assert_eq!(load(home.path()), now);
        std::fs::write(file(home.path()), "{").unwrap();
        assert_eq!(load(home.path()), AtLogin::default());
    }
}
