//! What a reset still has to delete, written down before the first thing goes and struck out after the last. A daemon
//! killed anywhere between leaves it, and nothing starts on what is left ([`Place::barred`]) until the next daemon has
//! deleted the rest (`crate::resets_owed`): the person asked for an empty instance, and data half removed is not data to
//! start on.
//!
//! It is a permission to delete, so it lies with what it is about and never in the project's folder, which is copied,
//! restored from a backup and committed:
//!
//! | What is owed                        | Where it is written                                  | Who has it        |
//! |-------------------------------------|------------------------------------------------------|-------------------|
//! | a module's or an app's data folder  | the mark `clusters/<name>.resetting`, beside it      | the folder        |
//! | a container and its volumes         | the record `resets/<container>.json` under doze's home, whose engine has them | the container's name |
//!
//! A mark says nothing more: the folder beside it is owed. A record says who asked (`project`, `block`), and by name what
//! they agreed to lose: `containers` and `volumes`; `folders`, where doze's own notes on those lie. Of such a folder
//! nothing else goes, for no container wrote it; `stacks`, the stack names those were made under, whose labels
//! prove them the block's; and `empty`, that the block then starts empty. Two projects whose stacks have one name have one
//! container, and so one record: it stops both.
//!
//! The project's own part is in its record of which tasks ran (`.doze/state.json`). The tasks that ran against the data
//! are told that it is new after the record is written and before anything is deleted, so whoever has that file, moved,
//! copied or restored, has it say so.
//!
//! doze.hcl can put the data folder, or doze's whole home, inside the project (`data_dir`, `home`). What is written there
//! travels with it after all: it stops the block, and a person is asked before anything goes ([`Whose::MayBeACopy`]).
//!
//! Where the daemon can die, for a container (a module is the same with its folder and its mark):
//!
//! | Dies                             | Written | Told | Still there             | The next start                 |
//! |----------------------------------|---------|------|-------------------------|--------------------------------|
//! | before the record is written     | no      | no   | everything              | nothing: the reset never began |
//! | after the record is written      | yes     | no   | everything              | tells the tasks, deletes all   |
//! | after the tasks were told        | yes     | yes  | everything              | deletes all of it              |
//! | after the container stopped      | yes     | yes  | everything              | deletes all of it              |
//! | after the container went         | yes     | yes  | the volumes, the notes  | deletes the rest               |
//! | between two volumes              | yes     | yes  | a volume, the notes     | deletes the rest               |
//! | after the volumes went           | yes     | yes  | the notes               | deletes the notes              |
//! | after the notes went             | yes     | yes  | nothing                 | removes the record             |
//! | after the record went            | no      | yes  | nothing                 | nothing: the reset was done    |
//!
//! A reset that is refused, or fails, before the first thing goes leaves the record or the mark as it found it
//! ([`or_as_before`]).
//!
//! What can happen to a project meanwhile. What is deleted is in every row what the record names, which is what was agreed
//! to, or nothing:
//!
//! | Meanwhile                                           | What the next start does                                   |
//! |-----------------------------------------------------|------------------------------------------------------------|
//! | the project's folder was moved                      | deletes the rest: the folder that asked is gone, and this one has its container |
//! | it was copied, and the copy starts first            | deletes nothing: the container waits for the project that asked, and the copy's tasks are told |
//! | it was copied, and it starts itself                 | deletes the rest; the copy is then refused, for the container is this one's (`container/namesake.rs`) |
//! | both run                                            | only one of them has the container (`container/namesake.rs`) |
//! | the project's `.doze` came back from a backup, before the reset is finished | deletes the rest                   |
//! | the same, after it                                  | nothing: there is no record; its tasks run again if it was taken once they were told |
//! | it was committed and cloned to another machine      | nothing: there is no record                                |
//! | doze.hcl has no such block (another branch)         | nothing, until the block is back; then the rest            |
//! | the block is a module or an app now                 | deletes nothing: the folder is the module's or the app's, and the record keeps the container until the block is one again |
//! | the stack has another name (another branch)         | deletes what the record names, and nothing the block has under its name now, which it starts on meanwhile |
//! | the project is gone, and nothing has its container  | nothing: no daemon asks for it                             |
//! | the record does not read                            | deletes nothing: the container waits until a person asks for the reset again |
//! | a mark an older doze wrote                          | deletes the folder beside it, as that doze did             |
//!
//! Both are tested row by row in `container/reset_steps_tests.rs` and `container/reset_travel_tests.rs`. A task is left
//! `done` on an empty database only where the copy or the backup is from before the tasks were told: such a copy could
//! as well be from before the reset, and nothing in it is about this database.

use doze_backup::given_up::GivenUp;
use doze_engine::Stack;
use doze_order::Order;
use serde_json::{Value, json};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long another daemon's reset of the same container is waited for: it stops the container, which has its own stop time.
const RESET_WITHIN: Duration = Duration::from_secs(120);

/// What a reset still has to delete (the module doc).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Owed {
    pub(crate) folders: Vec<PathBuf>,
    pub(crate) containers: Vec<String>,
    pub(crate) volumes: Vec<String>,
    pub(crate) stacks: Vec<String>,
    pub(crate) empty: bool,
}

impl Owed {
    /// What the person who asked for the reset agreed to lose: all it names.
    pub(crate) fn agreed(&self) -> Vec<String> {
        let folders = self
            .folders
            .iter()
            .map(|f| f.to_string_lossy().into_owned());
        let named = self.containers.iter().chain(&self.volumes).cloned();
        named.chain(folders).collect()
    }
}

/// Whose a record is, seen from one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Whose {
    /// This project asked for the reset.
    Ours,
    /// The project that asked is gone, and this one has its container: it was moved here, or takes its place.
    Successor,
    /// Another project asked, and is there to finish it.
    Another(PathBuf),
    /// It lies in this project's folder, so it may have come with a copy of what is finished elsewhere.
    MayBeACopy,
    /// It does not read: what it owes is not known.
    Unread,
}

/// A container's reset that is not finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Record {
    pub(crate) path: PathBuf,
    pub(crate) whose: Whose,
    pub(crate) owed: Owed,
}

/// What is owed of one block, and in the way of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Owing {
    /// The mark beside its data folder; `Some(false)`: it may have come with a copy of the project.
    pub(crate) mark: Option<bool>,
    pub(crate) record: Option<Record>,
}

impl Owing {
    /// What the record says; nothing when there is none, or it does not read.
    pub(crate) fn owed(&self) -> Owed {
        let owed = self.record.as_ref().map(|r| r.owed.clone());
        owed.unwrap_or_default()
    }

    /// The daemon may finish it by itself: the person asked for it here.
    pub(crate) fn may_finish(&self) -> bool {
        self.mark != Some(false) && (self.record.is_none() || self.asked_here())
    }

    /// It has a record, and a person asked for that reset in this project. No other project shares the container, or that
    /// reset had been refused, and none has started on it since.
    pub(crate) fn asked_here(&self) -> bool {
        let ours = |r: &Record| matches!(r.whose, Whose::Ours | Whose::Successor);
        self.record.as_ref().is_some_and(ours)
    }

    /// Why no reset can write its record: a folder has its name.
    pub(crate) fn no_place(&self) -> Option<String> {
        let path = &self.record.as_ref()?.path;
        path.is_dir().then(|| no_file(path))
    }
}

/// Where the resets of one project's blocks are written down.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Place {
    /// doze's home, whose containers engine the stack uses.
    home: PathBuf,
    project: PathBuf,
    /// The folder of the data folders.
    clusters: PathBuf,
}

impl Place {
    pub(crate) fn of(stack: &Stack) -> Place {
        let project = stack.state_file.parent().and_then(Path::parent);
        Place {
            home: stack.home.clone(),
            project: whole(project.unwrap_or(Path::new(""))),
            clusters: stack.data_dir.join("clusters"),
        }
    }

    /// The same of a doze.hcl whose daemon does not run.
    pub(crate) fn declared(cfg: &doze_config::Config) -> Place {
        Place {
            home: PathBuf::from(&cfg.home),
            project: whole(Path::new(&cfg.dir)),
            clusters: Path::new(&cfg.data_dir).join("clusters"),
        }
    }

    /// The same of the daemon of the shared containers of the doze home `home`.
    pub(crate) fn shared(home: &Path) -> Place {
        let project = doze_projects::shared::config(home);
        Place {
            home: home.to_path_buf(),
            project: whole(project.parent().unwrap_or(home)),
            clusters: doze_projects::shared::key(home).dir().join("clusters"),
        }
    }

    /// Whether anything that was asked for here is not finished, of whatever block.
    pub(crate) fn owes(&self) -> bool {
        let ours = |r: &Written| self.seen(r).whose == Whose::Ours;
        let marked = |e: std::fs::DirEntry| e.path().extension().is_some_and(|x| x == "resetting");
        self.all_records(None).iter().any(ours)
            || std::fs::read_dir(&self.clusters).is_ok_and(|all| all.flatten().any(marked))
    }

    /// The folder doze keeps for the project.
    pub(crate) fn data_dir(&self) -> &Path {
        self.clusters.parent().unwrap_or(&self.clusters)
    }

    pub(crate) fn mark(&self, block: &str) -> PathBuf {
        self.clusters.join(format!("{block}.resetting"))
    }

    pub(crate) fn data(&self, block: &str) -> PathBuf {
        self.clusters.join(block)
    }

    fn records(&self) -> PathBuf {
        self.home.join("resets")
    }

    /// The record of the reset of `container`, for one that has none yet.
    pub(crate) fn record(&self, container: &str) -> PathBuf {
        self.records().join(format!("{container}.json"))
    }

    /// Something at `path` would go along with a copy of the project's folder.
    fn travels(&self, path: &Path) -> bool {
        let known = !self.project.as_os_str().is_empty();
        known && real(path).starts_with(real(&self.project))
    }

    /// Every record; `container`: whose it is taken for when the folder of the records cannot be read.
    fn all_records(&self, container: Option<&str>) -> Vec<Written> {
        let dir = match std::fs::read_dir(self.records()) {
            Ok(dir) => dir,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Vec::new(),
            Err(_) => {
                let unread = container.map(|c| Written::read(self.record(c)));
                return unread.into_iter().collect();
            }
        };
        let mut all: Vec<PathBuf> = dir
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        all.order();
        all.into_iter().map(Written::read).collect()
    }

    /// What is owed of `block`; `container`: the name of its container, when it is one.
    pub(crate) fn owing(&self, block: &str, container: Option<&str>) -> Owing {
        // One that cannot be looked at may be there.
        let mark = self.mark(block).try_exists().unwrap_or(true);
        let all = self.all_records(container);
        let of_what_it_was = || {
            let data = self.data(block);
            let its = || all.iter().filter(|r| r.of(&self.project, block));
            let folder = its().find(|r| r.owed.folders.contains(&data));
            folder.or_else(|| its().next())
        };
        let record = match container {
            Some(c) => all.iter().find(|r| r.stops(c)),
            None => of_what_it_was(),
        };
        Owing {
            mark: mark.then(|| !self.travels(&self.clusters)),
            record: record.map(|r| self.seen(r)),
        }
    }

    /// The resets that this project asked for of the containers `block` had, but for the one it has now
    /// (`container`; `None`: it is none now). They are in the way of nothing of that one's.
    pub(crate) fn of_old_names(&self, block: &str, container: Option<&str>) -> Vec<Record> {
        let all = self.all_records(None);
        let old = all
            .iter()
            .filter(|r| r.of(&self.project, block) && !container.is_some_and(|c| r.stops(c)));
        old.map(|r| self.seen(r))
            .filter(|r| r.whose == Whose::Ours)
            .collect()
    }

    fn seen(&self, r: &Written) -> Record {
        let whose = match &r.asked {
            None => Whose::Unread,
            _ if self.travels(&r.path) => Whose::MayBeACopy,
            Some((project, _)) if real(project) == real(&self.project) => Whose::Ours,
            Some((project, _)) if project.is_dir() => Whose::Another(project.clone()),
            Some(_) => Whose::Successor,
        };
        Record {
            path: r.path.clone(),
            whose,
            owed: r.owed.clone(),
        }
    }

    /// Waits, for [`RESET_WITHIN`], for a reset of `container` that another doze daemon is doing, and keeps others off until it is dropped: two
    /// copies of a project that is gone may both be its successor.
    pub(crate) fn alone(&self, container: &str) -> Result<doze_os::fs::Lock, String> {
        let path = self.records().join(format!("{container}.lock"));
        let held = doze_os::fs::create_private(&self.records())
            .and_then(|()| doze_os::fs::lock_within(&path, RESET_WITHIN));
        held.map_err(|err| format!("{} could not be locked first ({err})", path.display()))
    }

    /// The data folders that go in a reset of `block`: its own, and those `owing` names.
    pub(crate) fn folders(&self, owing: &Owing, block: &str) -> Vec<PathBuf> {
        let mut all = owing.owed().folders;
        let own = self.data(block);
        if !all.contains(&own) {
            all.push(own);
        }
        all
    }

    /// What was agreed to be deleted, by what is written down.
    pub(crate) fn agreed(&self, owing: &Owing, block: &str) -> Vec<String> {
        let marked = owing.mark.is_some().then(|| self.data(block));
        let mut all = owing.owed().agreed();
        all.extend(marked.map(|f| f.to_string_lossy().into_owned()));
        all
    }

    /// Why nothing of `block` may start; `None`: nothing is owed that is in the way. A container would start on anything
    /// that is left of it, anything else only on its folder. It reads files, never the engine.
    /// A restore that is not done is in the way in the same manner (`crate::restores`).
    pub(crate) fn barred(&self, block: &str, container: Option<&str>) -> Option<String> {
        self.half_reset(block, container).or_else(|| {
            let restore = self.half_restored(block, container);
            restore.map(doze_backup::note::Barred::why)
        })
    }

    /// The part of [`Place::barred`] that is a reset's.
    pub(crate) fn half_reset(&self, block: &str, container: Option<&str>) -> Option<String> {
        let owing = self.owing(block, container);
        self.in_the_way(&owing, block, container.is_some())
            .then(|| why(&owing, block))
    }

    /// The part that is a restore's.
    pub(crate) fn half_restored(
        &self,
        block: &str,
        container: Option<&str>,
    ) -> Option<doze_backup::note::Barred> {
        crate::restores::barred(&self.home, &self.data(block), container)
    }

    /// See `crate::restores::giving_up`.
    pub(crate) fn giving_up(
        &self,
        block: &str,
        container: Option<&str>,
    ) -> Result<GivenUp, String> {
        crate::restores::giving_up(&self.home, &self.data(block), container)
    }

    /// `owing` is in the way of a start of `block`.
    pub(crate) fn in_the_way(&self, owing: &Owing, block: &str, container: bool) -> bool {
        let data = self.data(block);
        let stops = |r: &Record| container || r.owed.folders.contains(&data);
        owing.mark.is_some() || owing.record.as_ref().is_some_and(stops)
    }

    /// Writes down that `owed` of `block` is to be deleted, at `path`.
    pub(crate) fn write(&self, path: &Path, block: &str, owed: &Owed) -> Result<(), String> {
        let folders: Vec<_> = owed.folders.iter().map(|f| f.to_string_lossy()).collect();
        let text = json!({
            "project": self.project.to_string_lossy(),
            "block": block,
            "folders": folders,
            "containers": owed.containers,
            "volumes": owed.volumes,
            "stacks": owed.stacks,
            "empty": owed.empty,
        });
        put(path, text.to_string().as_bytes())
    }

    /// Marks the data folder of `block` as one to be deleted.
    pub(crate) fn write_mark(&self, block: &str) -> Result<(), String> {
        put(&self.mark(block), b"")
    }
}

/// A record as it is on disk.
struct Written {
    path: PathBuf,
    /// The project and the block; `None`: it does not read.
    asked: Option<(PathBuf, String)>,
    owed: Owed,
}

impl Written {
    fn read(path: PathBuf) -> Written {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let (asked, owed) =
            parse(&text).map_or_else(Default::default, |(p, b, o)| (Some((p, b)), o));
        Written { path, asked, owed }
    }

    /// `block` of `project` asked for it.
    fn of(&self, project: &Path, block: &str) -> bool {
        let asked = self.asked.as_ref();
        asked.is_some_and(|(p, b)| b == block && real(p) == real(project))
    }

    /// It is in the way of `container`: that is what it is called.
    fn stops(&self, container: &str) -> bool {
        self.path.file_stem().is_some_and(|s| s == container)
    }
}

/// A record whole, or nothing: with a part of it missing, what was agreed to is not known.
fn parse(text: &str) -> Option<(PathBuf, String, Owed)> {
    let v: Value = serde_json::from_slice(text.as_bytes()).ok()?;
    let names = |key: &str| -> Option<Vec<String>> {
        let all = v.get(key)?.as_array()?.iter();
        all.map(|n| n.as_str().map(str::to_owned)).collect()
    };
    let owed = Owed {
        folders: names("folders")?.into_iter().map(PathBuf::from).collect(),
        containers: names("containers")?,
        volumes: names("volumes")?,
        stacks: names("stacks")?,
        empty: v.get("empty")?.as_bool()?,
    };
    let project = v.get("project")?.as_str()?.into();
    Some((project, v.get("block")?.as_str()?.to_owned(), owed))
}

fn why(owing: &Owing, block: &str) -> String {
    let finish = format!("`doze reset {block}` finishes it");
    let half = "a reset of it is not finished, and nothing starts on what is left of its data";
    let copy = "what says so is in this project's folder, so it may have come with a copy";
    match owing.record.as_ref().map(|r| (&r.whose, &r.path)) {
        Some((Whose::Another(folder), _)) => format!(
            "a reset of its container, which the project in {} asked for, is not finished, and nothing starts on what is left of its data: start doze there (`doze up`), which finishes it. When it does not, because the project there has another stack name by now or is another project, `doze reset {block}` here finishes it",
            folder.display()
        ),
        Some((Whose::Unread, path)) if path.is_dir() => format!(
            "{half}: {}, then run `doze reset {block}`, which shows first what it deletes",
            no_file(path)
        ),
        Some((Whose::Unread, path)) => format!(
            "{half}: {} says what was to be deleted, and does not read: {finish}, and shows first what it deletes",
            path.display()
        ),
        Some((Whose::MayBeACopy, _)) => format!("{half}: {copy}: {finish}"),
        None if owing.mark == Some(false) => format!("{half}: {copy}: {finish}"),
        _ => format!("{half}: {finish}"),
    }
}

fn no_file(path: &Path) -> String {
    format!(
        "{} is a folder, where doze writes a file that says what a reset deletes: move it away, for doze did not make it",
        path.display()
    )
}

/// A project's folder as another project can know it: doze.hcl may be named from inside it.
fn whole(dir: &Path) -> PathBuf {
    let dir = match dir.as_os_str().is_empty() {
        true => Path::new("."),
        false => dir,
    };
    std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf())
}

/// `path` with its links resolved, as far as it is there.
pub(crate) fn real(path: &Path) -> PathBuf {
    for up in path.ancestors() {
        if let (Ok(real), Ok(rest)) = (std::fs::canonicalize(up), path.strip_prefix(up)) {
            // Joined with nothing it would end in a slash.
            return if rest.as_os_str().is_empty() {
                real
            } else {
                real.join(rest)
            };
        }
    }
    path.to_path_buf()
}

/// Writes `path` whole or not at all, and only answers once a power cut cannot take it back: what is there already says
/// what was deleted before, and nothing may be deleted that no file says.
pub(crate) fn put(path: &Path, text: &[u8]) -> Result<(), String> {
    let write = || {
        let dir = path.parent().unwrap_or(Path::new("."));
        doze_os::fs::create_private(dir)?;
        let mut new = path.as_os_str().to_owned();
        new.push(".new");
        let mut f = std::fs::File::create(&new)?;
        io::Write::write_all(&mut f, text)?;
        kept(&f, Path::new(&new))?;
        drop(f);
        std::fs::rename(&new, path)?;
        kept_in(dir)?;
        // The folder itself may be new.
        dir.parent().map_or(Ok(()), kept_in)
    };
    write()
        .map_err(|err: io::Error| format!("{} could not be written first ({err})", path.display()))
}

/// Does `doing`, which writes into `path` what may be deleted, and makes ready for that. When it fails nothing is deleted,
/// so `path` is again as it was: left there, it would have the next start delete what is there then.
pub(crate) fn or_as_before(
    path: &Path,
    doing: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let before = match std::fs::read(path) {
        Ok(text) => Some(text),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => {
            return Err(format!(
                "{} could not be written first ({err})",
                path.display()
            ));
        }
    };
    let Err(why) = doing() else {
        return Ok(());
    };
    let back = match before {
        Some(text) => put(path, &text),
        None => remove(path),
    };
    Err(match back {
        Ok(()) => why,
        Err(err) => format!(
            "{why}. {} still says that it is to be deleted, and could not be put right ({err}): the next start of doze deletes it, unless you delete that file first",
            path.display()
        ),
    })
}

/// Strikes out what `path` says: what it names is gone. Answered once a power cut cannot bring it back, for it would
/// delete what the block has written since.
pub(crate) fn remove(path: &Path) -> Result<(), String> {
    let gone = match std::fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => Err(err),
        Ok(()) => kept_in(path.parent().unwrap_or(Path::new("."))),
    };
    gone.map_err(|err| format!("{}: {err}", path.display()))
}

/// What is in the folder `dir`, by name, is on the disk.
pub(crate) fn kept_in(dir: &Path) -> io::Result<()> {
    // Windows cannot open a folder to flush it; its file system journals what is in one.
    if cfg!(unix) {
        kept(&std::fs::File::open(dir)?, dir)?;
    }
    Ok(())
}

/// What `f`, the file or folder at `path`, holds is on the disk.
fn kept(f: &std::fs::File, path: &Path) -> io::Result<()> {
    #[cfg(test)]
    tests::KEPT.with_borrow_mut(|all| all.push(path.to_path_buf()));
    let _ = path;
    f.sync_all()
}

#[cfg(test)]
#[path = "reset_note_tests.rs"]
mod tests;
