//! Whose a container is, when two project folders give one stack name and a container of one name: the engine's names
//! and labels say the stack and the block, never a folder, so the two would have one container and one set of volumes.
//! One rule, for a start and for a reset ([`whose`]):
//!
//! | It is                    | When                                                                 | A start | A reset |
//! |--------------------------|----------------------------------------------------------------------|---------|---------|
//! | this folder's            | the note says so; or no other folder has it                          | goes on | goes on |
//! | another folder's         | the note says so, and that one is there and has it still             | refused while the engine has anything of it | refused |
//! | not known                | there is no note, and what doze remembers does not tell              | goes on | refused |
//!
//! The note, `<home>/held/<container>.json`, names the folder the container was made for or first started in. It lies
//! beside the engine whose container it is, and is written over when the container goes to another folder: a label of the
//! container could not be, for a folder that was moved would have to make its container again to say so.
//!
//! Another folder has it when its doze.hcl gives the same names now, or when it last ran under that stack name, as the
//! record doze keeps of each project says: on another branch, or with a new name it has not been started under, its data
//! is still what it made. Once it has run under another name, that is where its data is. The folder itself under another
//! spelling, or through a symbolic link, is not another. When its doze.hcl is not there, the disk says whether it was
//! moved ([`Kept::of`]):
//!
//! | Its folder                                                          | Is                             | Has it still |
//! |---------------------------------------------------------------------|--------------------------------|--------------|
//! | is not there, and the disk it was on is                             | moved, or deleted              | no           |
//! | is there, with nothing in it but what doze writes (`.doze`)         | moved while its daemon ran     | no           |
//! | is there, with other files                                          | on a git branch without doze.hcl | yes, until a person lets go of it (`let_go.rs`) |
//! | is not there, nor the disk it was on; or it cannot be looked into   | away                           | yes          |
//!
//! Names of two stacks, or of two blocks of one, can come out the same too: `a` with `b-c`, and `a-b` with `c`. There the
//! labels tell, and come first (`made_for.rs`): what they say another block made is never this one's, and a start and a
//! reset are both refused; and so is a container without a word of doze's. A volume without one is judged as if there were
//! no clash.
//!
//! A container from before there were notes: a start of a block leaves its log and its data folder with doze, and a
//! refused one leaves neither. When only this folder has them it is this one's, when only the other has them it is that
//! one's, and that is noted. When both have them, both used it, and nothing says who was first: neither is stopped from
//! starting, as before. When neither has, it is noted as the one's that starts first: a folder that was moved, most often.

use super::request::is_shared;
use super::reset::Has;
use super::{ContainerPlanner, Want, engine};
use crate::reset_note;
use crate::share::project;
use crate::worktree;
use doze_config::{Config, Kind};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long the engine may take to say, before a start, whether there is anything to take; past it the start goes on to
/// `prepare`, which asks again on a thread that may wait.
const ASKED_WITHIN: Duration = Duration::from_millis(250);

/// Whose the container is (the module doc).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Whose {
    Ours,
    Theirs(Other),
    Unknown(Other),
}

/// Who made a container that is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Made {
    Here,
    /// Another folder, another block, or a person.
    Elsewhere,
    /// It cannot be told whether it was another project, with what speaks for that.
    Unsure(String),
}

/// Another project that has the container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Other {
    folder: PathBuf,
    /// Its doze.hcl has the container as it is; else it had it when it last ran, as far as is known.
    now: bool,
    /// It last ran under the same stack name.
    ran_as: bool,
    /// It has started the block.
    started: bool,
    file: File,
}

/// The doze.hcl of another project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum File {
    Reads,
    Unread,
    /// The folder is there without it.
    Missing,
    /// The folder is not there, and may be again.
    Away,
}

/// The project that has the containers of a stack's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub folder: PathBuf,
    /// How it has them, as a sentence begins.
    pub has: String,
    /// It ran under the name: with another one in its doze.hcl it has to run once before it lets go of it.
    pub must_run: bool,
}

impl Other {
    /// It started the block, or that is not known: where it keeps its data is in its doze.hcl.
    fn may_have_started(&self) -> bool {
        self.started || self.file != File::Reads
    }

    pub(super) fn folder(&self) -> &Path {
        &self.folder
    }

    /// It has no doze.hcl now, so a person may let go of it.
    pub(super) fn has_no_file(&self) -> bool {
        self.file == File::Missing
    }

    /// How it has the container, as a sentence begins.
    fn has(&self, stack: &str) -> String {
        let folder = self.folder.display();
        match self.file {
            File::Missing => format!(
                "{} (it may be on another git branch): that project last ran with the same stack name, {stack},",
                self.no_file(stack)
            ),
            File::Away => format!(
                "the project in {folder}, which cannot be looked at now, last ran with the same stack name, {stack},"
            ),
            _ if self.now => format!("the project in {folder} has the same stack name, {stack},"),
            _ => format!("the project in {folder} last ran with the same stack name, {stack},"),
        }
    }

    /// That its doze.hcl is not there, as it is said of a project that shares a container.
    pub(super) fn no_file(&self, stack: &str) -> String {
        let folder = self.folder.to_string_lossy();
        doze_projects::shared::no_file(stack, &folder)
            .unwrap_or_else(|| format!("{stack}'s folder {folder} has no doze.hcl now"))
    }
}

/// What the disk says of a project folder whose doze.hcl is not there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kept {
    /// It was moved or deleted: nothing is kept for it.
    Gone,
    Missing,
    Away,
}

impl Kept {
    fn of(folder: &Path) -> Kept {
        if project::gone(&folder.to_string_lossy()) {
            return Kept::Gone;
        }
        let Ok(mut inside) = std::fs::read_dir(folder) else {
            return Kept::Away;
        };
        let dozes = |e: std::io::Result<std::fs::DirEntry>| {
            e.is_ok_and(|e| [".doze", ".DS_Store"].iter().any(|n| e.file_name() == *n))
        };
        match inside.all(dozes) {
            true => Kept::Gone,
            false => Kept::Missing,
        }
    }

    fn file(self) -> Option<File> {
        match self {
            Kept::Gone => None,
            Kept::Missing => Some(File::Missing),
            Kept::Away => Some(File::Away),
        }
    }
}

impl ContainerPlanner {
    /// Why a reset is refused: another project has the container too, or may have.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(super) fn not_to_reset(&self) -> Option<String> {
        match self.whose() {
            Whose::Ours => None,
            Whose::Theirs(o) | Whose::Unknown(o) => Some(not_to_reset(&o, &self.want)),
        }
    }

    /// Why a start is refused: what has the block's names is another block's, or another project has the container and
    /// there is something of it to take. Nothing is asked once the container was made ready here.
    pub(super) fn taken(&self) -> Option<String> {
        if self.prepared().is_some() {
            return None;
        }
        let theirs = match self.whose() {
            Whose::Theirs(o) => Some(o),
            _ => None,
        };
        if let Some(o) = &theirs {
            // Before this start leaves anything that the next look could take for a start of the block.
            self.note(&o.folder);
        }
        let has = engine::find(&self.socket, &self.want, ASKED_WITHIN).ok()?;
        self.anothers(&has).or_else(|| {
            let o = theirs.filter(|_| !has.is_empty())?;
            Some(self.not_to_start(&o))
        })
    }

    /// Takes the container for this folder, or refuses with why. What it answers is held until the container is made:
    /// of two daemons that start at once with a name nobody has yet, one is first.
    pub(super) fn take(&self) -> Result<Option<doze_os::fs::Lock>, String> {
        let held = self.turn();
        let has = engine::find(&self.socket, &self.want, self.says_within)?;
        if let Some(why) = self.anothers(&has) {
            return Err(why);
        }
        let other = match self.whose() {
            Whose::Ours => None,
            Whose::Theirs(o) => Some((o, true)),
            Whose::Unknown(o) => Some((o, false)),
        };
        if let Some((o, theirs)) = other
            && !has.is_empty()
        {
            if theirs {
                self.note(&o.folder);
                return Err(self.not_to_start(&o));
            }
            if o.may_have_started() {
                return Ok(held);
            }
        }
        self.note(&self.dir);
        Ok(held)
    }

    /// The turn to say whose the container is; `None`: a lock that cannot be had stops nobody's own container.
    pub(super) fn turn(&self) -> Option<doze_os::fs::Lock> {
        let path = self.noted_at().with_extension("lock");
        let dir = path.parent().unwrap_or(Path::new("."));
        let held = doze_os::fs::create_private(dir).and_then(|()| doze_os::fs::lock(&path));
        held.ok()
    }

    /// Who made the container `v`, which has the block's name, when no daemon of this folder runs to say.
    pub(crate) fn maker(&self, v: &doze_containers_proto::control::ContainerView) -> Made {
        if self.want.container_elses(&v.request.labels).is_some() {
            return Made::Elsewhere;
        }
        match self.whose() {
            Whose::Ours => Made::Here,
            Whose::Theirs(_) => Made::Elsewhere,
            Whose::Unknown(o) => {
                let its = o.has(&self.want.stack);
                Made::Unsure(its.trim_end_matches(',').to_owned())
            }
        }
    }

    /// Another project folder has the container: nothing this one does is to stop it, put it to sleep or take it up.
    pub(super) fn is_another_folders(&self) -> bool {
        matches!(self.whose(), Whose::Theirs(_))
    }

    /// The same of what the engine has by the container's name: another block's, or another folder's.
    pub(super) fn is_anothers(&self) -> bool {
        let made = |v: &doze_containers_proto::control::ContainerView| {
            self.want.container_elses(&v.request.labels).is_some()
        };
        self.is_another_folders()
            || engine::found(&self.socket, &self.want).is_ok_and(|v| v.as_ref().is_some_and(made))
    }

    /// Why nothing that has the block's names is touched: another block made one of those the engine `has`.
    pub(super) fn anothers(&self, has: &Has) -> Option<String> {
        let containers = has
            .containers
            .iter()
            .map(|c| ("container", &c.name, &c.request.labels));
        let volumes = has.volumes.iter().map(|v| ("volume", &v.name, &v.labels));
        let its = |name: &String| *name == self.want.container || self.want.volumes.contains(name);
        containers.chain(volumes).find_map(|(what, name, labels)| {
            let who = match what {
                "container" => self.want.container_elses(labels),
                _ => self.want.elses(labels),
            };
            let who = who.filter(|_| its(name))?;
            Some(who.refusal(what, name))
        })
    }

    pub(super) fn whose(&self) -> Whose {
        self.whose_without(None)
    }

    /// The other project that a start here would have to share the container's data with, once this one has the state folder
    /// `old` and the stack's name that goes with it: that is not another's then. What a start only refuses while the engine
    /// has something of it is refused here either way, when the name is `new` to this folder.
    pub(super) fn in_the_way(&self, old: &Path, new: bool) -> Option<Holder> {
        let o = match self.whose_without(Some(old)) {
            Whose::Theirs(o) => o,
            Whose::Unknown(o) if new && o.may_have_started() => o,
            _ => return None,
        };
        let has =
            || engine::find(&self.socket, &self.want, ASKED_WITHIN).is_ok_and(|h| !h.is_empty());
        (new || has()).then(|| Holder {
            has: o.has(&self.want.stack),
            must_run: o.ran_as,
            folder: o.folder,
        })
    }

    fn whose_without(&self, old: Option<&Path>) -> Whose {
        // Shared containers have one daemon, whatever the folder of the project that asks.
        if is_shared(&self.want.stack) {
            return Whose::Ours;
        }
        let here = reset_note::real(&self.dir);
        let noted = noted(&self.noted_at());
        if noted.as_ref() == Some(&here) {
            return Whose::Ours;
        }
        let (others, moved) = self.others(&here, old);
        let its = |n: PathBuf| {
            let found = others.iter().find(|o| reset_note::real(&o.folder) == n);
            found.cloned().or_else(|| self.unrecorded(n))
        };
        if let Some(o) = noted.and_then(its) {
            return Whose::Theirs(o);
        }
        // The one that says most against this folder.
        let Some(first) = others.iter().max_by_key(|o| o.may_have_started()) else {
            return Whose::Ours;
        };
        match others.iter().find(|o| o.started && o.ran_as) {
            Some(o) if !self.started(&here) && moved.is_none() => Whose::Theirs(o.clone()),
            None if self.started(&here) && !first.may_have_started() => Whose::Ours,
            _ => Whose::Unknown(first.clone()),
        }
    }

    /// The folder of a project that is gone, whose container this one goes on with: said at its first start, for it may be
    /// that project, moved, or a new one that has its stack name by chance. `None` once this folder has started the block,
    /// and when the engine has nothing of it.
    pub(super) fn inherits(&self) -> Option<PathBuf> {
        if is_shared(&self.want.stack) || self.uninstalled().is_some() {
            return None;
        }
        let here = reset_note::real(&self.dir);
        if noted(&self.noted_at()).as_ref() == Some(&here) || self.started(&here) {
            return None;
        }
        let (_, moved) = self.others(&here, None);
        let from = moved.filter(|_| self.whose() == Whose::Ours)?;
        let has = engine::find(&self.socket, &self.want, ASKED_WITHIN).ok()?;
        (!has.is_empty() && self.anothers(&has).is_none()).then_some(from)
    }

    /// The other projects that have the container; and the folder of one that had it and is gone, which this may be, moved.
    /// The state folder `old` is none of theirs.
    fn others(&self, here: &Path, old: Option<&Path>) -> (Vec<Other>, Option<PathBuf>) {
        let (mut others, mut moved) = (Vec::new(), None);
        for p in doze_projects::list(&self.home) {
            if Some(p.dir()) == old {
                continue;
            }
            let config = PathBuf::from(&p.config);
            let ran_as = p.name == self.want.stack;
            let mut started = has_started(p.dir(), &self.want.block);
            let Some(folder) = config.parent().filter(|f| reset_note::real(f) != here) else {
                continue;
            };
            let there = config.is_file();
            let read = there.then(|| read(&config, &self.home).ok()).flatten();
            let file = match (there, &read) {
                (true, Some(_)) => File::Reads,
                (true, None) => File::Unread,
                (false, _) => match Kept::of(folder).file() {
                    Some(file) => file,
                    None => {
                        if ran_as && started {
                            moved = Some(folder.to_path_buf());
                        }
                        continue;
                    }
                },
            };
            let now = read.as_ref().is_some_and(|c| declares(c, &self.want));
            started |= read
                .as_ref()
                .map(|c| Path::new(&c.data_dir))
                .is_some_and(|dir| Some(dir) != old && has_started(dir, &self.want.block));
            if now || ran_as {
                others.push(Other {
                    folder: folder.to_path_buf(),
                    now,
                    ran_as,
                    started,
                    file,
                });
            }
        }
        (others, moved)
    }

    /// This folder has started the block, under any spelling of it.
    fn started(&self, here: &Path) -> bool {
        let block = &self.want.block;
        let its = |p: &doze_projects::Project| {
            let folder = Path::new(&p.config).parent().map(reset_note::real);
            folder.as_deref() == Some(here) && has_started(p.dir(), block)
        };
        has_started(self.place.data_dir(), block) || doze_projects::list(&self.home).iter().any(its)
    }

    /// The project in `folder`, which the note names and doze keeps no record of, when its doze.hcl has the container, or
    /// is not there to say.
    fn unrecorded(&self, folder: PathBuf) -> Option<Other> {
        let config = folder.join("doze.hcl");
        let file = if config.is_file() {
            let cfg = read(&config, &self.home).ok()?;
            declares(&cfg, &self.want).then_some(File::Reads)?
        } else {
            let of = |p: &doze_projects::Project| {
                let its = Path::new(&p.config).parent().map(reset_note::real);
                its.as_ref() == Some(&folder)
            };
            // It has run as another stack since.
            if doze_projects::list(&self.home).iter().any(of) {
                return None;
            }
            Kept::of(&folder).file()?
        };
        Some(Other {
            folder,
            now: file == File::Reads,
            ran_as: false,
            started: false,
            file,
        })
    }

    fn noted_at(&self) -> PathBuf {
        let name = format!("{}.json", self.want.container);
        self.home.join("held").join(name)
    }

    /// Notes that the container is the project's in `folder`. One that cannot be written stops nobody: what doze
    /// remembers of the projects is left to tell.
    fn note(&self, folder: &Path) {
        if let Err(e) = self.write_note(folder) {
            crate::say::say(format_args!("container {}: {e}", self.want.block));
        }
    }

    /// Notes that it is this project's, as a person said.
    pub(super) fn note_here(&self) -> Result<(), String> {
        self.write_note(&self.dir)
    }

    fn write_note(&self, folder: &Path) -> Result<(), String> {
        let (path, folder) = (self.noted_at(), reset_note::real(folder));
        if noted(&path).as_ref() == Some(&folder) {
            return Ok(());
        }
        let text = serde_json::json!({ "project": folder.to_string_lossy() }).to_string();
        reset_note::put(&path, text.as_bytes())
    }

    fn not_to_start(&self, o: &Other) -> String {
        let or = match o.has_no_file() {
            true => {
                ". Or `doze up`, at a terminal, asks whether to let the other go and go on with its container and data here"
            }
            false => "",
        };
        let how = worktree::own_name(&self.want.stack, &self.dir, &o.folder).unwrap_or_else(|| {
            let hcl = self.dir.join("doze.hcl");
            format!(
                "Give this project its own `stack = \"…\"` in {}",
                hcl.display()
            )
        });
        format!(
            "{} and the container {} and its data are its own. {how}: it then starts beside the other, empty{or}",
            o.has(&self.want.stack),
            self.want.container
        )
    }
}

/// The folder the note at `path` names; `None`: there is none, or it does not read.
fn noted(path: &Path) -> Option<PathBuf> {
    let text = std::fs::read(path).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&text).ok()?;
    Some(PathBuf::from(v.get("project")?.as_str()?))
}

/// A start of `block` left its log or its data folder in `data_dir`.
fn has_started(data_dir: &Path, block: &str) -> bool {
    doze_logstore::dir_of(data_dir).join(block).exists()
        || data_dir.join("clusters").join(block).exists()
}

/// `cfg` has the container of `want`. One that it shares is another, with a name and data of its own.
fn declares(cfg: &Config, want: &Want) -> bool {
    let own = |i: &doze_config::Instance| i.kind() == Kind::Container && i.shared().is_none();
    let its = |i: &doze_config::Instance| i.name == want.block && own(i);
    cfg.stack() == want.stack && cfg.instances.iter().any(its)
}

fn not_to_reset(o: &Other, want: &Want) -> String {
    let container = &want.container;
    let shares = if o.now {
        format!(
            "so the two share the container {container} and its volumes, and its data would go too"
        )
    } else {
        format!(
            "so the container {container} and its volumes may be its own too, whatever its doze.hcl says now, and its data would go with them"
        )
    };
    let or = match o.has_no_file() {
        true => format!(
            ". Or `doze reset {}`, at a terminal, asks whether to let the other go first",
            want.block
        ),
        false => String::new(),
    };
    let has = o.has(&want.stack);
    format!(
        "{has} {shares}: to keep them apart, give one of the two another `stack = \"…\"` in its doze.hcl and start it. A renamed stack starts empty, and no longer sees the data it has now{or}"
    )
}

/// Its shape: what it declares under doze's `home`, with nothing fetched or started.
fn read(config: &Path, home: &Path) -> Result<Config, String> {
    let path = config.to_string_lossy();
    let home = home.to_string_lossy().into_owned();
    let env = std::collections::BTreeMap::from([("DOZE_HOME".to_owned(), home)]);
    crate::entry::with_options(
        env!("CARGO_PKG_VERSION"),
        &doze_config::NoModules,
        env,
        |o| doze_config::load_shape(&path, o),
    )
}

#[cfg(test)]
#[path = "namesake_tests.rs"]
mod tests;
