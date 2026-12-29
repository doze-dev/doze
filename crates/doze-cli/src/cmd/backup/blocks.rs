//! The blocks a backup or a restore is about, each with what the daemon that runs it says of its data: the project's, or
//! the one of the shared containers.

use crate::cmd::ask::{Asker, Stop};
use crate::cmd::verbs::Looked;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::Mode;
use crate::shared;
use crate::stack::{self, daemon_error};
use doze_backup::manifest::LeftOut;
use doze_backup::{Place, Spot};
use doze_control::{Connection, DataView, DataVolume, Error, Request};
use doze_daemon::container::{FirstStart, VOLUME_LABEL};
use std::path::{Path, PathBuf};

/// The part a folder is.
pub(crate) const FOLDER: &str = "data";

pub(crate) struct Blocks {
    pub(crate) ask: Asker,
    /// The daemon of the shared containers, when one of the blocks is one.
    pub(crate) shared: Option<Connection>,
    /// The project's stack, and its folder as the daemon has it.
    pub(crate) stack: String,
    pub(crate) project: PathBuf,
    pub(crate) all: Vec<Block>,
    /// What the project has and is not in `all`, for its first start is not finished ([`Blocks::without_unfinished`]).
    pub(crate) unfinished: Vec<LeftOut>,
}

pub(crate) struct Block {
    pub(crate) name: String,
    /// Its name among the shared containers; empty when it is the project's own.
    pub(crate) shared: String,
    pub(crate) data: DataView,
    /// A folder's bytes; `None`: there is nothing in it.
    folder: Option<u64>,
}

/// One part of a block's data that is there.
pub(crate) struct PartOf<'a> {
    pub(crate) name: &'a str,
    pub(crate) path: &'a str,
    pub(crate) volume: bool,
}

impl PartOf<'_> {
    pub(crate) fn kind_said(&self) -> String {
        match self.volume {
            true => format!("volume {}", self.name),
            false => "its data folder".into(),
        }
    }
}

impl Block {
    #[cfg(test)]
    pub(crate) fn for_tests(name: &str, kind: &str, image: &str) -> Block {
        Block {
            name: name.into(),
            shared: String::new(),
            data: DataView {
                name: name.into(),
                kind: kind.into(),
                image: image.into(),
                ..DataView::default()
            },
            folder: None,
        }
    }

    pub(crate) fn is_folder(&self) -> bool {
        matches!(self.data.kind.as_str(), "module" | "app")
    }

    /// What of it there is to copy, and its bytes.
    pub(crate) fn parts(&self) -> impl Iterator<Item = (PartOf<'_>, u64)> {
        let folder = self.folder.map(|bytes| {
            let part = PartOf {
                name: FOLDER,
                path: "",
                volume: false,
            };
            (part, bytes)
        });
        let volumes = self.data.volumes.iter().filter(|v| v.there).map(|v| {
            let part = PartOf {
                name: &v.name,
                path: &v.path,
                volume: true,
            };
            (part, v.bytes)
        });
        folder.into_iter().chain(volumes)
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.parts().map(|(_, b)| b).sum()
    }

    /// Where the part `name` is, there or not.
    pub(crate) fn spot(&self, name: &str) -> Option<Spot> {
        let place = if self.is_folder() {
            (name == FOLDER).then(|| Place::Folder(self.data.folder.clone().into()))
        } else {
            let its = self.data.volumes.iter().find(|v| v.name == name);
            its.map(|v| Place::Volume {
                name: v.volume.clone(),
                container: self.data.container.clone(),
                labels: v.labels.clone(),
            })
        };
        Some(Spot {
            block: self.name.clone(),
            part: name.to_owned(),
            place: place?,
        })
    }

    /// The image that wrote the data in its volumes, and its digest: the one that was last ready on them, which doze.hcl may
    /// not name any more. `None`: it is not known.
    pub(crate) fn written_by(&self) -> Option<(String, String)> {
        let there = self.data.volumes.iter().filter(|v| v.there);
        let id = |v: &DataVolume| v.labels.get(VOLUME_LABEL).cloned().unwrap_or_default();
        let ids: Vec<(&str, String)> = there.map(|v| (v.volume.as_str(), id(v))).collect();
        let ids: Vec<(&str, &str)> = ids.iter().map(|(v, id)| (*v, id.as_str())).collect();
        FirstStart::in_folder(Path::new(&self.data.folder)).written_by(&ids)
    }

    /// That it is not known which image wrote its data, of a container that has some.
    pub(crate) fn unknown_writer(&self) -> Option<String> {
        let some = self.data.kind == "container" && self.data.volumes.iter().any(|v| v.there);
        let unknown = some && self.written_by().is_none();
        unknown.then(|| {
            format!(
                "it is not known which image wrote the data of {}: doze notes that each time {0} is ready, and has not yet",
                self.name
            )
        })
    }

    /// It has the same data that `was` had, there or not, and the same program reads it.
    pub(crate) fn is_still(&self, was: &Block) -> bool {
        let id = |v: &DataVolume| v.labels.get(VOLUME_LABEL).cloned();
        let same = |(is, was): (&DataVolume, &DataVolume)| {
            // One that was not there may have been made meanwhile, for the block's next start.
            is.volume == was.volume && (id(was).is_none() || id(is) == id(was))
        };
        let (is, was) = (&self.data, &was.data);
        let by = |d: &DataView| {
            let all = [&d.kind, &d.image, &d.module, &d.version, &d.not_replaced];
            all.map(String::clone)
        };
        by(is) == by(was)
            && is.volumes.len() == was.volumes.len()
            && is.volumes.iter().zip(&was.volumes).all(same)
    }

    /// What of the project, and it, is stopped for the copy.
    pub(crate) fn sleeps_all(&self) -> Vec<String> {
        self.data.sleeps.clone()
    }

    /// The other projects whose data it is too.
    pub(crate) fn others(&self, project: &Path) -> Vec<String> {
        let all = self.data.used_by.iter();
        let others = all.filter(|p| Path::new(&p.dir) != project);
        others.map(|p| p.name.clone()).collect()
    }
}

impl Blocks {
    pub(crate) fn bytes(&self) -> u64 {
        self.all.iter().map(Block::bytes).sum()
    }

    /// What the project has of these and a copy has not.
    pub(crate) fn left_out(&self) -> Vec<LeftOut> {
        let mut out = self.unfinished.clone();
        for b in &self.all {
            let none = b.parts().next().is_none() && b.data.left_out.is_empty();
            let left = |what: &str, why: &str| LeftOut {
                block: b.name.clone(),
                what: what.to_owned(),
                why: why.to_owned(),
            };
            if none && b.data.kind != "app" {
                out.push(left("its data", "it has written none yet"));
            }
            out.extend(b.data.left_out.iter().map(|l| left(&l.what, &l.why)));
        }
        out
    }

    /// Of a whole project: without those whose first start is not finished.
    pub(crate) fn without_unfinished(&mut self) {
        (self.all, self.unfinished) = finished(std::mem::take(&mut self.all));
    }

    /// What is stopped, once each.
    pub(crate) fn sleeps(&self) -> Vec<String> {
        stack::unique(
            &self
                .all
                .iter()
                .flat_map(Block::sleeps_all)
                .collect::<Vec<_>>(),
        )
    }

    /// `db, api and web sleep while they are copied`, and whose connections end; nothing when all is asleep.
    pub(crate) fn sleeps_said(&self, done: &str) -> String {
        let sleeps = self.sleeps();
        let mut out = match sleeps.as_slice() {
            [] => String::new(),
            [one] => format!("{one} sleeps while its data is {done}, and wakes after."),
            all => format!(
                "{} sleep while the data is {done}, and wake after.",
                super::listed(all)
            ),
        };
        for b in &self.all {
            let others = b.others(&self.project);
            if !others.is_empty() {
                let also = format!(
                    "{} is the shared container {}, which {} may use too: their connections to it end for that time.",
                    b.name,
                    b.shared,
                    super::listed(&others)
                );
                out = if out.is_empty() {
                    also
                } else {
                    format!("{out}\n{also}")
                };
            }
        }
        out
    }

    /// What the daemons say of the same blocks now.
    pub(crate) fn again(&self, mode: &Mode) -> Result<Vec<Block>, Diagnostic> {
        let names: Vec<String> = self.all.iter().map(|b| b.name.clone()).collect();
        let own = own(&self.ask, mode, &names)?;
        let shared = self.shared.as_ref();
        merged(own, |names| match shared {
            Some(c) => of(c, names).map_err(|e| daemon_error(&e, None)),
            None => Ok(Vec::new()),
        })
    }
}

/// Those of `all` that a copy of the whole project has, and why it has not the others. One whose first start runs would be cut,
/// and what one that was cut left is copied for who asks for it by name.
pub(crate) fn finished(all: Vec<Block>) -> (Vec<Block>, Vec<LeftOut>) {
    // One that may be whole can have a person's data in it: it goes with the others, and that is said.
    let cut = |b: &Block| {
        let how = &b.data.unfinished;
        !how.is_empty() && !doze_daemon::container::unfinished::may_be_whole(how)
    };
    let not = |b: &Block| b.data.refused.is_empty() && (b.data.sets_up || cut(b));
    let (out, all): (Vec<Block>, Vec<Block>) = all.into_iter().partition(not);
    let why = |b: &Block| match b.data.sets_up {
        true => "its first start is not finished: once it is, back it up again".to_owned(),
        false => {
            let how = &b.data.unfinished;
            format!("{how}. `doze backup {}` copies what is there", b.name)
        }
    };
    let left = |b: Block| LeftOut {
        what: "its data".into(),
        why: why(&b),
        block: b.name,
    };
    (all, out.into_iter().map(left).collect())
}

/// What is known of the blocks `names`; none: every one of the project's that has data. The daemons are started when
/// they are down, and wake nothing; `what`: the command that does it, as it is said then.
pub(crate) fn gather(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    names: &[String],
    what: &str,
) -> Result<Blocks, Diagnostic> {
    let names = stack::unique(names);
    let looked = Looked::new(ctx, mode, &names)?;
    let cfg = looked.stack.loader.shape(&looked.stack.project)?;
    let of_task = |n: &String| cfg.tasks.iter().any(|t| t.name == *n);
    if let Some(task) = names.iter().find(|n| of_task(n)) {
        return Err(Diagnostic::new(
            ids::NOTHING_TO_DO,
            format!("{task} is a task, and has no data of its own"),
        )
        .note("a backup notes which tasks have run against the data in it"));
    }
    let every = || {
        let all = stack::declared(&looked.snap).map(|v| v.name.clone());
        all.filter(|n| !of_task(n)).collect()
    };
    let wanted: Vec<String> = if names.is_empty() {
        every()
    } else {
        names.clone()
    };
    let project = folder_of(&cfg);
    let stack = cfg.stack();
    let (_, ask) = looked.connect(ctx, mode, what)?;
    let own = own(&ask, mode, &wanted)?;
    let mut conn = None;
    let (home, exe) = (ctx.home.clone(), ctx.host.daemon_exe());
    let mut all = merged(own, |names| {
        let said = shared::data(&home, exe.clone(), names)?;
        conn = shared::open(&home, mode.timeout)?;
        Ok(said)
    })?;
    if names.is_empty() {
        // An app that writes to no `$DATA` is most apps: not a word of it.
        all.retain(|b| b.data.kind != "app" || b.folder.is_some());
    }
    Ok(Blocks {
        ask,
        shared: conn,
        stack,
        project,
        all,
        unfinished: Vec::new(),
    })
}

/// The folder of the project, as its daemon names it.
pub(crate) fn folder_of(cfg: &doze_config::Config) -> PathBuf {
    let state = cfg.state_file();
    let project = state.parent().and_then(Path::parent);
    let project = project.unwrap_or(Path::new(""));
    std::fs::canonicalize(project).unwrap_or_else(|_| project.to_owned())
}

/// What `b` has now is left from a restore that was stopped halfway.
pub(crate) fn half_restored(b: &Block) -> Diagnostic {
    let what = format!("the data of {} is half replaced", b.name);
    Diagnostic::new(ids::DAEMON_REFUSED, what).note(b.data.half_restored.clone())
}

fn own(ask: &Asker, mode: &Mode, names: &[String]) -> Result<Vec<DataView>, Diagnostic> {
    match ask.call_while(Request::data(names), mode.timeout, &mut || {}) {
        Ok(r) => Ok(r.data),
        Err(Stop::Interrupted) => Err(interrupted()),
        Err(Stop::Failed(e)) => Err(refused(&e)),
    }
}

pub(crate) fn of(conn: &Connection, names: &[String]) -> Result<Vec<DataView>, Error> {
    conn.call(Request::data(names)).map(|r| r.data)
}

pub(crate) fn refused(e: &Error) -> Diagnostic {
    match e {
        Error::Daemon { message, .. } if message.starts_with("unknown op") => Diagnostic::new(
            ids::DAEMON_REFUSED,
            "the stack's daemon is from an older doze, which cannot do this",
        )
        .fix("doze down, then doze up"),
        e => daemon_error(e, None),
    }
}

pub(crate) fn interrupted() -> Diagnostic {
    Diagnostic::new(ids::INTERRUPTED, "interrupted")
}

/// Each block with what is known of its data: of a shared container that is what its own daemon says, and how the
/// project uses it is what the project's does.
pub(super) fn merged(
    own: Vec<DataView>,
    shared: impl FnOnce(&[String]) -> Result<Vec<DataView>, Diagnostic>,
) -> Result<Vec<Block>, Diagnostic> {
    let theirs: Vec<String> = own
        .iter()
        .filter(|v| v.kind == "shared")
        .map(|v| v.container.clone())
        .collect();
    let theirs = if theirs.is_empty() {
        Vec::new()
    } else {
        shared(&theirs)?
    };
    own.into_iter()
        .map(|v| {
            let of = theirs
                .iter()
                .find(|t| v.kind == "shared" && t.name == v.container);
            let block = match of {
                Some(t) => Block {
                    name: v.name.clone(),
                    shared: v.container.clone(),
                    folder: None,
                    data: DataView {
                        name: v.name,
                        sleeps: v.sleeps.into_iter().chain(t.sleeps.clone()).collect(),
                        tasks: v.tasks,
                        ..t.clone()
                    },
                },
                None => Block {
                    name: v.name.clone(),
                    shared: String::new(),
                    folder: None,
                    data: v,
                },
            };
            measured(block)
        })
        .collect()
}

fn measured(mut b: Block) -> Result<Block, Diagnostic> {
    if b.is_folder() {
        let at = Path::new(&b.data.folder);
        let (there, bytes) = doze_backup::copy::measure(at)
            .map_err(|e| Diagnostic::new(ids::HOME_UNUSABLE, format!("{}: {e}", at.display())))?;
        b.folder = there.then_some(bytes);
    }
    Ok(b)
}
