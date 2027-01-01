//! What an instance says of a file that it is not restarted for, or not yet.

use crate::spoken::duration;
use doze_module_proto::msg::health::{Condition, Level};
use std::path::PathBuf;
use std::time::Duration;

/// When it is restarted for the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum When {
    /// After this long, whatever happens to the file meanwhile.
    In(Duration),
    /// Once the file was left alone for so long.
    Quiet(Duration),
    /// After this long: it was restarted so many times in a row, whatever for.
    InRow(u32, Duration),
    Never,
}

/// A file that is held.
#[derive(Debug, Clone)]
pub(super) struct Held {
    pub(super) path: PathBuf,
    /// It came or went, and stands for all that do so there.
    pub(super) came: bool,
    /// The names of the variables, of an `env_file`.
    pub(super) variables: Option<String>,
    pub(super) when: When,
}

/// How the words begin that are added to why it failed.
pub(super) const ITS_ENV_FILE: &str = "its env_file";
pub(super) const ITS_FILE: &str = "its watched file";

impl Held {
    /// How the file is called in a sentence.
    fn called(&self) -> String {
        if self.variables.is_some() {
            return ITS_ENV_FILE.into();
        }
        let file = self.path.file_name().unwrap_or(self.path.as_os_str());
        let file = file.to_string_lossy();
        match self.came {
            true => format!("a file such as {file}"),
            false => file.into_owned(),
        }
    }

    /// The same of the instance `name` that runs.
    pub(super) fn condition(&self, name: &str) -> Condition {
        let (id, older) = match self.variables {
            None => ("behind_own_files", "files"),
            Some(_) => ("behind_env_file", "variables"),
        };
        let (file, path) = (self.called(), self.path.display());
        let what = match self.when {
            When::In(wait) => format!(
                "{file} changed after each of its last starts, and it is restarted for that after {} (doze restart {name} does it now)",
                duration(wait)
            ),
            When::Quiet(quiet) => format!(
                "{file} changed after each of its last starts, and it is restarted once that is left alone for {} (doze restart {name} does it now)",
                duration(quiet)
            ),
            When::InRow(times, wait) => format!(
                "restarted {times} times in a row by changes right after its starts, the last of {file}: the next start waits {} (doze restart {name} does it now; a pattern in watch that begins with \"!\" leaves such files out)",
                duration(wait)
            ),
            When::Never => format!("{file} changes after each of its starts (doze restart {name})"),
        };
        Condition {
            id: id.into(),
            level: Some(Level::Warn),
            title: format!("runs with older {older}: {what}"),
            detail: match &self.variables {
                None if self.came => format!(
                    "{path}: if the program makes such files itself, leave them out with one more pattern in watch that begins with \"!\""
                ),
                None => format!(
                    "{path}: if the program writes it itself, leave it out with one more pattern in watch: \"!**/{file}\""
                ),
                Some(names) => format!("{path}: {names}"),
            },
            fix: None,
            doc: None,
        }
    }

    /// The same of one that failed, whose program has none of its files.
    pub(super) fn besides(&self) -> String {
        let file = match self.variables {
            None if self.came => format!("{ITS_FILE}s: {}", self.called()),
            None => format!("{ITS_FILE} {}", self.called()),
            Some(_) => ITS_ENV_FILE.into(),
        };
        let next = match self.when {
            When::In(wait) => {
                format!(
                    "changed during its last starts; the next try is after {}",
                    duration(wait)
                )
            }
            When::Quiet(quiet) => format!(
                "changed during its last starts; the next try is once that is left alone for {}",
                duration(quiet)
            ),
            When::InRow(times, wait) => format!(
                "changed during its last starts, {times} in a row; the next try is after {}",
                duration(wait)
            ),
            When::Never => {
                "changes during each of its starts, and it is not started for that again".into()
            }
        };
        format!("{file} {next}")
    }
}
