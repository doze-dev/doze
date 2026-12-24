//! The note a reset keeps while it is under way: what is still to be deleted. It is written before the first thing goes
//! and removed after the last, so a daemon killed anywhere between leaves it, and the next one deletes the rest before
//! anything can start (`crate::resets_owed`): the person asked for an empty instance, and data half removed is not data
//! to start on.
//!
//! It is `<name>.resetting` beside the project's record of which tasks ran (`.doze/state.json`), because the two are
//! one story: a project folder that is moved takes both with it, and the container and volumes, which go by the stack's
//! name, are still its own.
//!
//! What the note holds is enough to finish by:
//!
//! | Field        | What it says                                                                                    |
//! |--------------|-------------------------------------------------------------------------------------------------|
//! | `folder`     | the instance's data folder is still to go. Only a former container's note ever says it is not   |
//! | `containers` | the containers still to go, by name                                                             |
//! | `volumes`    | the volumes still to go, by name: the unnamed ones are known only from a container that goes first |
//! | `stacks`     | the stack names those were made under, whose labels prove them the block's                      |
//!
//! Where the daemon can die, what is on disk then, and what the next start does (tested row by row in
//! `container/reset_steps_tests.rs`):
//!
//! | Dies                                       | Note       | Still there                 | The next start                     |
//! |--------------------------------------------|------------|-----------------------------|------------------------------------|
//! | before the note is written                 | none       | everything                  | nothing: the reset never began     |
//! | after the note is written                  | everything | everything                  | deletes all of it                  |
//! | after the container stopped                | everything | everything                  | deletes all of it                  |
//! | after the container went                   | everything | the volumes, the folder     | deletes the volumes and the folder |
//! | between two volumes                        | everything | a volume, the folder        | deletes the volume and the folder  |
//! | after the volumes went                     | everything | the folder                  | deletes the folder                 |
//! | after the folder went                      | everything | the tasks' records          | has the tasks run again            |
//! | after the tasks were told to run again     | everything | nothing                     | removes the note                   |
//! | after the note went                        | none       | nothing                     | nothing: the reset was done        |
//! | a block that is no container any more: before its folder went | `folder`, volumes | the folder, the volumes | deletes the folder, keeps the volumes' names |
//! | the same, after its folder went            | volumes    | the volumes                 | nothing: it may start; the volumes wait until it is a container again |

use std::path::{Path, PathBuf};

/// What a reset still has to delete (the module doc's table).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Owed {
    pub(crate) folder: bool,
    pub(crate) containers: Vec<String>,
    pub(crate) volumes: Vec<String>,
    pub(crate) stacks: Vec<String>,
}

impl Owed {
    /// An instance's data folder and nothing else.
    pub(crate) fn folder() -> Owed {
        Owed {
            folder: true,
            ..Owed::default()
        }
    }

    /// It names something of a container's.
    pub(crate) fn of_container(&self) -> bool {
        !(self.containers.is_empty() && self.volumes.is_empty())
    }

    /// The instance must not start before this is gone: a container would start on any of it, anything else only on its
    /// folder.
    pub(crate) fn in_the_way(&self, container: bool) -> bool {
        container || self.folder
    }

    /// What the person who asked for the reset agreed to lose: all the note names; `data`: the folder.
    pub(crate) fn agreed(&self, data: &Path) -> Vec<String> {
        let folder = self.folder.then(|| data.to_string_lossy().into_owned());
        let named = self.containers.iter().chain(&self.volumes).cloned();
        named.chain(folder).collect()
    }

    fn text(&self) -> String {
        let mut v = serde_json::Map::from_iter([("folder".to_owned(), self.folder.into())]);
        for (key, names) in [
            ("containers", &self.containers),
            ("volumes", &self.volumes),
            ("stacks", &self.stacks),
        ] {
            if !names.is_empty() {
                v.insert(key.to_owned(), names.clone().into());
            }
        }
        serde_json::Value::Object(v).to_string()
    }

    /// Reads a note. One that does not read, or in part, names nothing of what is missing and still owes the folder: a
    /// container's reset is then asked for again, since what the engine has is on no list.
    fn read(text: &str) -> Owed {
        let v = serde_json::from_str::<serde_json::Value>(text).unwrap_or_default();
        let names = |key: &str| {
            let all = v.get(key).and_then(serde_json::Value::as_array);
            all.into_iter()
                .flatten()
                .filter_map(|n| n.as_str().map(str::to_owned))
                .collect()
        };
        Owed {
            folder: v.get("folder").and_then(serde_json::Value::as_bool) != Some(false),
            containers: names("containers"),
            volumes: names("volumes"),
            stacks: names("stacks"),
        }
    }
}

/// Where the note of a reset of `name` is, beside the project's `state_file`.
pub(crate) fn path(state_file: &Path, name: &str) -> PathBuf {
    state_file.with_file_name(format!("{name}.resetting"))
}

/// The same, of an instance the engine runs.
pub(crate) fn of(e: &doze_engine::Engine, name: &str) -> PathBuf {
    path(&e.stack().state_file, name)
}

/// What the note says is still to be deleted; `None`: no reset is under way.
pub(crate) fn read(note: &Path) -> Option<Owed> {
    match std::fs::read(note) {
        Ok(text) => Some(Owed::read(&String::from_utf8_lossy(&text))),
        Err(_) => note.is_file().then(Owed::folder),
    }
}

/// Writes the note whole or not at all (a file beside it, renamed over it): one that is there already names what was
/// deleted before, and must not be lost to a crash here.
pub(crate) fn write(note: &Path, owed: &Owed) -> Result<(), String> {
    let write = || {
        if let Some(dir) = note.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut new = note.as_os_str().to_owned();
        new.push(".new");
        let mut f = std::fs::File::create(&new)?;
        std::io::Write::write_all(&mut f, owed.text().as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&new, note)
    };
    write().map_err(|err: std::io::Error| {
        format!("{} could not be written first ({err})", note.display())
    })
}

/// Last: with the note gone the reset is done, and the instance starts empty. A block that is no container any more
/// keeps what `waits` of the container it was; its folder is not on that list, for it fills again.
pub(crate) fn close(note: &Path, waits: Option<&Owed>) -> Result<(), String> {
    if let Some(owed) = waits {
        let rest = Owed {
            folder: false,
            ..owed.clone()
        };
        return write(note, &rest);
    }
    match std::fs::remove_file(note) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_note_reads_back_and_a_broken_one_still_owes_the_folder() {
        let owed = Owed {
            folder: false,
            containers: vec!["shop-db".into()],
            volumes: vec!["a".into(), "b".into()],
            stacks: vec!["shop".into()],
        };
        assert_eq!(Owed::read(&owed.text()), owed);
        assert_eq!(Owed::read(&Owed::folder().text()), Owed::folder());
        assert_eq!(Owed::folder().text(), r#"{"folder":true}"#);
        for text in ["", "{", "[]", r#"{"volumes":3}"#, r#"{"folder":"no"}"#] {
            assert_eq!(Owed::read(text), Owed::folder(), "{text}");
        }
        let gone = Path::new("/nowhere/.doze/db.resetting");
        assert_eq!(read(gone), None);
        assert_eq!(path(Path::new("/nowhere/.doze/state.json"), "db"), gone);
    }
}
