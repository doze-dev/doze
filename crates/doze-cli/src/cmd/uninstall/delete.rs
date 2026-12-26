//! The doze home's files, deleted: looked at once more first, for something may have started since the yes, and of the data
//! only what the yes was given for.

use super::files::{self, Files};
use super::ours::REGISTRY;
use super::run::{Run, Stop};
use super::steps::{Step, Steps, engine_data_waits};
use super::{app, found};
use doze_containers_cli::engine_data;
use doze_doctor::others;
use doze_os::fs::shown;
use std::path::{Path, PathBuf};

impl Run<'_, '_> {
    /// Doze's folder, but what is still needed, and the data when it was asked for.
    pub(super) fn files(&mut self, steps: &Steps) -> Result<(), Stop> {
        if !steps.has(Step::Files) && !steps.has(Step::Data) {
            // Nothing else is doze's in there.
            self.alone = self.alone.take().filter(|_| cfg!(unix));
            files::remove_made(&self.ctx.home, &[self.ctx.home.join("locks")]);
            return Ok(());
        }
        self.go_on()?;
        let home = self.ctx.home.clone();
        let found = found::look(self.ctx, self.delete_data);
        if self.in_use(&found.running()) {
            return Ok(());
        }
        // The app that opens now waits, and goes when it finds its folder gone.
        let app = app::hold(&home);
        if app.is_err() && self.in_use(&["the Doze app".to_owned()]) {
            return Ok(());
        }
        // Windows removes no folder with an open file in it.
        let app = app.ok().flatten().filter(|_| cfg!(unix));
        let mut now = found.files_now(&home, &self.agreed);
        // Ours is held in there until the data is gone, and the registry shows until then that doze made this home.
        let last = ["locks", if self.delete_data { REGISTRY } else { "locks" }];
        now.made
            .retain(|at| !last.iter().any(|name| at.ends_with(name)));
        for (at, disk) in &now.disks {
            if !self.agreed.disks.iter().any(|(was, _)| was == at) {
                let why = "a disk is mounted there since you were asked";
                self.fail(
                    Step::Data,
                    format!("{} stays: {why}: {}", shown(at), shown(disk)),
                    "unmount it",
                );
            }
        }
        let left = files::remove_made(&home, &now.made);
        if left.is_empty() && !now.made.is_empty() {
            self.say("doze's own files are gone");
        }
        self.not_deleted(left);
        if self.delete_data {
            self.go_on()?;
            self.data(&found, &now, &home);
        }
        self.alone = self.alone.take().filter(|_| cfg!(unix));
        // What the data was in is empty now, and what is not doze's may have come meanwhile.
        let last = found.files_now(&home, &self.agreed);
        let left = files::remove_made(&home, &last.made);
        self.not_deleted(left);
        if !self.delete_data || !found.own {
            let new = last.unknown.into_iter();
            // Of a project's folder what was said is what is still in it.
            let said = |at: &PathBuf| self.agreed.unknown.iter().any(|p| p.starts_with(at));
            self.came = new.filter(|at| !said(at)).collect();
        }
        files::remove_empty(&home);
        drop(app);
        Ok(())
    }

    /// Whether what goes is used now, by `who` or by what could not be stopped before. It is said, and all that is left stays.
    pub(super) fn in_use(&mut self, who: &[String]) -> bool {
        if who.is_empty() && !self.running {
            return false;
        }
        let home = shown(&self.ctx.home);
        let (why, fix) = if self.running {
            let fix = "it goes once nothing of doze runs";
            (format!("{home} is still in use"), fix)
        } else {
            let fix = "stop it first: its files stay until then";
            (format!("{home} is still in use: {}", who.join(", ")), fix)
        };
        self.fail(Step::Files, why, fix);
        true
    }

    /// The data that a yes was given for, and none that is new since.
    fn data(&mut self, found: &found::Found, now: &Files, home: &Path) {
        let before = self.failed.len();
        let elsewhere = now.elsewhere(home);
        let mut any = false;
        let waits = engine_data_waits(found, self.delete_data);
        if let Some(at) = now.projects.as_ref().filter(|_| waits) {
            let why = "stays until the engine's data is deleted, for it says which volumes in there are yours";
            self.fail(Step::Data, format!("{}: {why}", shown(at)), "");
        } else if let Some(at) = &now.projects {
            any = true;
            // Of a folder somebody named as doze's home, what is not doze's is never doze's to delete.
            let theirs = self.agreed.unknown.as_slice();
            let theirs = if found.own { theirs } else { &[] };
            let r = files::remove_projects(at, &self.agreed.each_project, theirs);
            if r.all() {
                self.not_deleted(files::remove_made(home, &now.with_projects));
            }
            for at in r.in_use {
                self.fail(
                    Step::Data,
                    format!("{} is still in use", shown(&at)),
                    "run doze down in its folder",
                );
            }
            for at in r.new {
                self.new_since(&at);
            }
            self.not_deleted(r.left);
        }
        any |= self.backups(now, home);
        let agreed = [self.agreed.engine.as_slice(), &self.agreed.unknown].concat();
        let unknown = now.unknown.iter().filter(|_| found.own);
        // The engine's folder after what somebody else put in it.
        for at in unknown.chain(&now.engine) {
            any = true;
            if agreed.contains(at) && now.engine.as_ref() == Some(at) {
                self.not_deleted(engine_data::delete(at).err().into_iter().collect());
            } else if agreed.contains(at) {
                self.not_deleted(files::remove([at]));
            } else {
                self.new_since(at);
            }
        }
        if !any || self.failed.len() > before {
            return;
        }
        let still = found.files_now(home, &self.agreed);
        if still.projects.is_some() || still.engine.is_some() || !still.backups.is_empty() {
            return;
        }
        match elsewhere.first() {
            None => self.say("the data in doze's folder is deleted"),
            Some((_, to)) => self.say(&format!(
                "the data in doze's folder is deleted; what is in {} is still there",
                shown(to)
            )),
        }
    }

    /// The backups; whether there were any. Where their folder is a link, the link goes and they stay.
    fn backups(&mut self, now: &Files, home: &Path) -> bool {
        let shelf = home.join(super::backups::FOLDER);
        for b in &now.backups {
            if !self.agreed.backups.contains(b) {
                self.new_since(&b.at);
            } else if !files::is_link(&shelf) {
                self.not_deleted(files::remove([&b.at]));
            }
        }
        if !now.backups.is_empty() && files::is_link(&shelf) {
            self.not_deleted(files::remove([&shelf]));
        }
        !now.backups.is_empty()
    }

    fn new_since(&mut self, at: &Path) {
        self.fail(
            Step::Data,
            format!("{} is new since you were asked, and stays", shown(at)),
            "",
        );
    }

    fn not_deleted(&mut self, left: Vec<(PathBuf, std::io::Error)>) {
        for (at, e) in left {
            let why = format!("{}: {e}", shown(&at));
            if self.failed.iter().any(|f| f.why == why) {
                continue;
            }
            self.fail(Step::Files, why, format!("delete {}", shown(&at)));
        }
    }
}

/// The names' own files, once the names are off: from a home that stays whole only the record of its routes goes, which are
/// off too.
pub(super) fn forget(now: &found::Found) {
    if now.doubt.is_some() || now.mixed {
        doze_names::routes::Routes::open(now.machine.home()).remove_all();
    } else {
        others::forget_files(&now.machine, "doze uninstall");
    }
}
