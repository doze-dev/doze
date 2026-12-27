//! The deleting of a reset, in its order: what is to go is written down, the tasks that ran against it are told, it goes,
//! and what was written down is struck out (`crate::reset_note` says what each step leaves, and why in this order).

use crate::container::ContainerPlanner;
use crate::container::reset::{Found, NotReset, was_container};
use crate::reset_note::{self, Owed, Owing, Place, Record};
use crate::reset_plan::{Folders, NOT_THE_CONTAINERS, Tasks, folder_held, not_agreed, view};
use doze_control::ResetView;
use doze_engine::Engine;
use std::path::Path;

/// A reset to be done. It blocks.
#[derive(Debug)]
pub(crate) struct Wipe<'a> {
    pub(crate) engine: &'a Engine,
    pub(crate) name: &'a str,
    /// Its container, when it is one.
    pub(crate) container: Option<&'a ContainerPlanner>,
    /// What a person agreed to lose, by name: nothing else of a container's is deleted.
    pub(crate) agreed: &'a [String],
    /// A person asks for it now; else it was agreed to before, and is finished.
    pub(crate) asked_now: bool,
}

impl Wipe<'_> {
    /// Does it, and answers what it did to a container.
    pub(crate) fn run(&self) -> Result<Option<ResetView>, NotReset> {
        let place = Place::of(&self.engine.stack());
        let its = self.container.map(|p| p.want().container.as_str());
        let alone = its.map(|c| place.alone(c)).transpose();
        let _alone = alone.map_err(NotReset::before)?;
        let owing = place.owing(self.name, its);
        // One an earlier reset left half done is still that, however early this one ends.
        let half = place.in_the_way(&owing, self.name, its.is_some());
        if !half && !self.asked_now {
            // Another daemon has finished it meanwhile, and what is there now is new.
            return Ok(None);
        }
        let did = match self.container {
            Some(p) if self.asked_now || owing.record.is_some() => {
                self.of_container(p, &place, &owing).map(Some)
            }
            // Of a container that has a mark and no record, the folder is all that is owed.
            _ => self.of_folder(&place, &owing),
        };
        did.map_err(|not| NotReset {
            begun: not.begun || half,
            ..not
        })
    }

    /// Its container and volumes, then doze's notes on them.
    fn of_container(
        &self,
        p: &ContainerPlanner,
        place: &Place,
        owing: &Owing,
    ) -> Result<ResetView, NotReset> {
        let earlier = owing.record.as_ref();
        let path = earlier.map_or_else(|| place.record(&p.want().container), |r| r.path.clone());
        let folders = place.folders(owing, self.name);
        let its = Folders::of(place, owing, self.name);
        let mut held = ResetView::default();
        its.say(&mut held);
        let mut tasks = None;
        // The last look before anything goes: what it found is what is deleted.
        let mut begin = |found: &Found| {
            let told = tasks.insert(Tasks::of(self.engine, self.name)?);
            let deletes: Vec<_> = found.deletes.iter().chain(&held.deletes).cloned().collect();
            if let Some(why) = not_agreed(&deletes, self.agreed, &found.fresh) {
                return Err(why);
            }
            let owed = Owed {
                folders: folders.clone(),
                ..found.owed.clone()
            };
            let old = place.giving_up(self.name, Some(&p.want().container))?;
            reset_note::or_as_before(&path, || {
                place.write(&path, self.name, &owed)?;
                if found.empty {
                    told.tell(self.engine, self.name)?;
                }
                old.done()
            })
        };
        let shared = self.asked_now && !owing.asked_here();
        let found = p.reset(&owing.owed(), shared, &mut begin)?;
        let mut did = view(found);
        its.say(&mut did);
        its.delete().map_err(NotReset::midway)?;
        if owing.mark.is_some() {
            remove_migrating_note(&place.data(self.name))?;
        }
        self.remove_sockets()?;
        if let Some(tasks) = tasks {
            tasks.put(&mut did);
        }
        self.strike(&path)?;
        self.strike(&place.mark(self.name))?;
        Ok(did)
    }

    /// Its data folder, when a person asks for it or its mark says that it is owed. Of a block that was a container when an
    /// earlier reset was cut short, the container and its volumes are left, and stay written down for when it is one
    /// again: the engine is asked only about a container's block. That reset leaves the folder.
    fn of_folder(&self, place: &Place, owing: &Owing) -> Result<Option<ResetView>, NotReset> {
        let (own, mark) = (place.data(self.name), place.mark(self.name));
        let was = owing.record.as_ref();
        let tasks = was.map(|_| Tasks::of(self.engine, self.name)).transpose();
        let tasks = tasks.map_err(NotReset::before)?;
        let held = was.and_then(|_| folder_held(&own));
        let goes = self.asked_now || owing.mark.is_some();
        let tell = || match &tasks {
            Some(tasks) => tasks.tell(self.engine, self.name),
            None => Ok(()),
        };
        let begun = if goes {
            place.giving_up(self.name, None).and_then(|old| {
                reset_note::or_as_before(&mark, || {
                    place.write_mark(self.name)?;
                    tell()?;
                    old.done()
                })
            })
        } else {
            tell()
        };
        begun.map_err(NotReset::before)?;
        if goes {
            remove_folder("data", &own).map_err(NotReset::midway)?;
            remove_migrating_note(&own)?;
        } else {
            remove_notes(&own).map_err(NotReset::midway)?;
        }
        self.remove_sockets()?;
        if self.engine.is_task(self.name) {
            self.engine.set_task_record(self.name, None);
        }
        for r in place.of_old_names(self.name, None) {
            self.keep_the_rest(place, &r, &own)?;
        }
        self.strike(&mark)?;
        Ok(was.map(|r| {
            let (gone, left) = match goes {
                true => (held, None),
                false => (None, held),
            };
            let mut did = was_container(&r.owed, gone);
            let why = |f: doze_control::ResetItemView| f.because(NOT_THE_CONTAINERS);
            did.leaves.extend(left.map(why));
            if let Some(tasks) = &tasks {
                tasks.put(&mut did);
            }
            did
        }))
    }

    /// The record without the folder `own`: it is gone, and fills again.
    fn keep_the_rest(&self, place: &Place, r: &Record, own: &Path) -> Result<(), NotReset> {
        let mut rest = r.owed.clone();
        rest.folders.retain(|f| f != own);
        if rest == r.owed {
            return Ok(());
        }
        let written = place.write(&r.path, self.name, &rest);
        written.map_err(NotReset::midway)
    }

    /// Its run folder.
    fn remove_sockets(&self) -> Result<(), NotReset> {
        let run = self.engine.stack().run_dir().join(self.name);
        remove_folder("sockets", &run).map_err(NotReset::midway)
    }

    fn strike(&self, path: &Path) -> Result<(), NotReset> {
        reset_note::remove(path).map_err(|err| {
            NotReset::midway(format!(
                "the data of {:?} is removed, but not the note that a reset is under way: {err}",
                self.name
            ))
        })
    }
}

/// Removes what doze notes in the folder `dir` of a container's volumes, and the folder when nothing else is in it.
pub(crate) fn remove_notes(dir: &Path) -> Result<(), String> {
    let mut rest = false;
    let all = match std::fs::read_dir(dir) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        all => all.map_err(|err| format!("reading {}: {err}", dir.display()))?,
    };
    for f in all {
        let f = f.map_err(|err| format!("reading {}: {err}", dir.display()))?;
        if crate::container::first_start::is_note(&f.file_name()) {
            reset_note::remove(&f.path())?;
        } else {
            rest = true;
        }
    }
    match rest {
        true => Ok(()),
        false => remove_folder("data", dir),
    }
}

/// A reset asked for in this project while its stack had another name, finished: the container and the volumes it names,
/// and none of what the block has under its name now, which may run meanwhile. It blocks.
#[derive(Debug)]
pub(crate) struct UnderOldName<'a> {
    pub(crate) engine: &'a Engine,
    pub(crate) name: &'a str,
    pub(crate) container: &'a ContainerPlanner,
    /// The record.
    pub(crate) path: &'a Path,
}

impl UnderOldName<'_> {
    /// Does it, and answers what it did; `None`: another daemon has done it.
    pub(crate) fn run(&self) -> Result<Option<ResetView>, NotReset> {
        let place = self.container.place();
        let old = self.path.file_stem().unwrap_or_default();
        let alone = place.alone(&old.to_string_lossy());
        let _alone = alone.map_err(NotReset::before)?;
        let now = Some(self.container.want().container.as_str());
        let mut all = place.of_old_names(self.name, now).into_iter();
        let Some(mut r) = all.find(|r| r.path == self.path) else {
            return Ok(None);
        };
        let again = self.tell(place, &mut r)?;
        let found = self.container.reset_old_name(&r.owed)?;
        reset_note::remove(self.path).map_err(NotReset::midway)?;
        Ok(Some(ResetView {
            again,
            ..view(found)
        }))
    }

    /// The tasks told, once, however often the rest fails: the record names no folder after. What is in the folder stays: the
    /// notes speak of the volumes under both names. Answers the tasks that run again.
    fn tell(&self, place: &Place, r: &mut Record) -> Result<Vec<String>, NotReset> {
        if r.owed.folders.is_empty() {
            return Ok(Vec::new());
        }
        let mut told = ResetView::default();
        if r.owed.empty {
            let tasks = Tasks::of(self.engine, self.name).map_err(NotReset::before)?;
            let done = tasks.tell(self.engine, self.name);
            done.map_err(NotReset::before)?;
            told.empty = true;
            tasks.put(&mut told);
        }
        r.owed.folders.clear();
        let written = place.write(self.path, self.name, &r.owed);
        written.map_err(NotReset::midway)?;
        Ok(told.again)
    }
}

/// Removes the folder `dir` with all in it, and answers once a power cut cannot bring it back. With a disk mounted in it all
/// of it stays.
pub(crate) fn remove_folder(what: &str, dir: &Path) -> Result<(), String> {
    doze_os::fs::no_disk_in(dir).map_err(|e| format!("removing its {what}: {e}"))?;
    let gone = doze_os::fs::remove_whole(dir).and_then(|()| match dir.parent() {
        Some(up) => reset_note::kept_in(up),
        None => Ok(()),
    });
    match gone {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(format!(
            "removing its {what}: {err}; part of {} is left",
            dir.display()
        )),
        _ => Ok(()),
    }
}

/// After the data: a reset cut short between the two leaves the note to refuse a start, never a start on what is left of
/// the data.
fn remove_migrating_note(data: &Path) -> Result<(), NotReset> {
    let note = migrating_note(data).filter(|n| n.is_file());
    match note.map(std::fs::remove_file) {
        Some(Err(err)) if err.kind() != std::io::ErrorKind::NotFound => Err(NotReset::midway(
            format!("removing the note of its migration: {err}"),
        )),
        _ => Ok(()),
    }
}

/// The note a module of an earlier doze left beside an instance's data folder while it moved the data to another version
/// (`<data folder>.migrating`, a plain file). It refuses every start until the move is mended. A reset starts over,
/// so the note goes with the data: nobody is left to remove a file by hand before an empty instance starts.
fn migrating_note(data: &Path) -> Option<std::path::PathBuf> {
    let name = data.file_name()?.to_string_lossy().into_owned();
    Some(data.with_file_name(format!("{name}.migrating")))
}
