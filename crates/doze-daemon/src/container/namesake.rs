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
//! is still what it made. Once it has run under another name, that is where its data is. A folder whose doze.hcl is gone
//! has nothing, so one that was moved keeps what it made; the folder itself under another spelling, or through a symbolic
//! link, is not another.
//!
//! Names of two stacks, or of two blocks of one, can come out the same too: `a` with `b-c`, and `a-b` with `c`. There the
//! labels tell, and come first ([`Want::elses`]): what they say another block made is never this one's, and a start and a
//! reset are both refused. What has no such labels is judged as if there were no clash.
//!
//! A container from before there were notes: a start of a block leaves its log and its data folder with doze, and a
//! refused one leaves neither. When only this folder has them it is this one's, when only the other has them it is that
//! one's, and that is noted. When both have them, both used it, and nothing says who was first: neither is stopped from
//! starting, as before. When neither has, it is noted as the one's that starts first: a folder that was moved, most often.

use super::request::Elses;
use super::reset::Has;
use super::{ContainerPlanner, Want, engine};
use crate::reset_note;
use doze_config::{Config, Kind};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long the engine may take to say, before a start, whether there is anything to take; past it the start goes on to
/// `prepare`, which asks again on a thread that may wait.
const ASKED_WITHIN: Duration = Duration::from_millis(250);

/// Whose the container is (the module doc).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Whose {
    Ours,
    Theirs(Other),
    Unknown(Other),
}

/// Another project that has the container.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Other {
    folder: PathBuf,
    /// Its doze.hcl has the container as it is; else it had it when it last ran, as far as is known.
    now: bool,
    /// It last ran under the same stack name.
    ran_as: bool,
    /// It has started the block.
    started: bool,
    /// Its doze.hcl does not read, so where it keeps its data is not known.
    unread: bool,
}

impl Other {
    /// It started the block, or that is not known.
    fn may_have_started(&self) -> bool {
        self.started || self.unread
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
        let path = self.noted_at().with_extension("lock");
        let dir = path.parent().unwrap_or(Path::new("."));
        // A lock that cannot be had stops nobody's own container.
        let held = std::fs::create_dir_all(dir).and_then(|()| doze_os::fs::lock(&path));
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
                return Ok(held.ok());
            }
        }
        self.note(&self.dir);
        Ok(held.ok())
    }

    /// Another project folder has the container: nothing this one does is to stop it, put it to sleep or take it up.
    pub(super) fn is_another_folders(&self) -> bool {
        matches!(self.whose(), Whose::Theirs(_))
    }

    /// The same of what the engine has by the container's name: another block's, or another folder's.
    pub(super) fn is_anothers(&self) -> bool {
        let made = |v: &doze_containers_proto::control::ContainerView| {
            self.want.elses(&v.request.labels).is_some()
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
            let who = self.want.elses(labels).filter(|_| its(name))?;
            Some(self.clashes(what, name, &who))
        })
    }

    /// `what` (a container, a volume) called `name` is `who`'s, and has a name of this block's.
    pub(super) fn clashes(&self, what: &str, name: &str, who: &Elses) -> String {
        let whose = match who {
            Elses::Stack(s, Some(b)) => format!("the block {b} of the stack {s}"),
            Elses::Stack(s, None) => format!("the stack {s}"),
            Elses::Block(b) => format!("the block {b} of this stack"),
        };
        let stack = match who {
            Elses::Stack(..) => "this stack its own `stack = \"…\"`, or ",
            Elses::Block(_) => "",
        };
        let volume = if what == "volume" {
            " or its volume"
        } else {
            ""
        };
        format!(
            "the {what} {name} was made for {whose}, whose names come out the same as this block's, and it stays as it is. Give {stack}this block{volume} another name in {}: it then starts beside the other, empty",
            self.dir.join("doze.hcl").display()
        )
    }

    fn whose(&self) -> Whose {
        let here = reset_note::real(&self.dir);
        let noted = noted(&self.noted_at());
        if noted.as_ref() == Some(&here) {
            return Whose::Ours;
        }
        let (others, moved) = self.others(&here);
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
            Some(o) if !self.started(&here) && !moved => Whose::Theirs(o.clone()),
            None if self.started(&here) && !first.may_have_started() => Whose::Ours,
            _ => Whose::Unknown(first.clone()),
        }
    }

    /// The other projects that have the container; and whether one that had it is gone, which this may be, moved.
    fn others(&self, here: &Path) -> (Vec<Other>, bool) {
        let (mut others, mut moved) = (Vec::new(), false);
        for p in doze_projects::list(&self.home) {
            let config = PathBuf::from(&p.config);
            let ran_as = p.name == self.want.stack;
            let mut started = has_started(p.dir(), &self.want.block);
            let Some(folder) = config.parent().filter(|_| config.is_file()) else {
                moved |= ran_as && started;
                continue;
            };
            if reset_note::real(folder) == here {
                continue;
            }
            let read = read(&config, &self.home).ok();
            let now = read.as_ref().is_some_and(|c| declares(c, &self.want));
            started |= read
                .as_ref()
                .is_some_and(|c| has_started(Path::new(&c.data_dir), &self.want.block));
            if now || ran_as {
                others.push(Other {
                    folder: folder.to_path_buf(),
                    now,
                    ran_as,
                    started,
                    unread: read.is_none(),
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

    /// The project in `folder`, which doze keeps no record of, when its doze.hcl has the container.
    fn unrecorded(&self, folder: PathBuf) -> Option<Other> {
        let cfg = read(&folder.join("doze.hcl"), &self.home).ok()?;
        declares(&cfg, &self.want).then_some(Other {
            folder,
            now: true,
            ran_as: false,
            started: false,
            unread: false,
        })
    }

    fn noted_at(&self) -> PathBuf {
        let name = format!("{}.json", self.want.container);
        self.home.join("held").join(name)
    }

    /// Notes that the container is the project's in `folder`. One that cannot be written stops nobody: what doze
    /// remembers of the projects is left to tell.
    fn note(&self, folder: &Path) {
        let (path, folder) = (self.noted_at(), reset_note::real(folder));
        if noted(&path).as_ref() == Some(&folder) {
            return;
        }
        let text = serde_json::json!({ "project": folder.to_string_lossy() }).to_string();
        if let Err(e) = reset_note::put(&path, text.as_bytes()) {
            crate::say::say(format_args!("container {}: {e}", self.want.block));
        }
    }

    fn not_to_start(&self, o: &Other) -> String {
        let has = if o.now { "has" } else { "last ran with" };
        format!(
            "the project in {} {has} the same stack name, {}, and the container {} and its data are its own. Give this project its own `stack = \"…\"` in {}: it then starts beside the other, empty",
            o.folder.display(),
            self.want.stack,
            self.want.container,
            self.dir.join("doze.hcl").display()
        )
    }
}

/// The folder the note at `path` names; `None`: there is none, or it does not read.
fn noted(path: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(PathBuf::from(v.get("project")?.as_str()?))
}

/// A start of `block` left its log or its data folder in `data_dir`.
fn has_started(data_dir: &Path, block: &str) -> bool {
    doze_logstore::dir_of(data_dir).join(block).exists()
        || data_dir.join("clusters").join(block).exists()
}

/// `cfg` has the container of `want`.
fn declares(cfg: &Config, want: &Want) -> bool {
    let its = |i: &doze_config::Instance| i.name == want.block && i.kind() == Kind::Container;
    cfg.stack() == want.stack && cfg.instances.iter().any(its)
}

fn not_to_reset(o: &Other, want: &Want) -> String {
    let (folder, stack, container) = (o.folder.display(), &want.stack, &want.container);
    let shares = if o.now {
        format!(
            "has the same stack name, {stack}, so the two share the container {container} and its volumes, and its data would go too"
        )
    } else {
        format!(
            "last ran with the same stack name, {stack}, so the container {container} and its volumes may be its own too, whatever its doze.hcl says now, and its data would go with them"
        )
    };
    format!(
        "the project in {folder} {shares}: to keep them apart, give one of the two another `stack = \"…\"` in its doze.hcl and start it. A renamed stack starts empty, and no longer sees the data it has now"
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
