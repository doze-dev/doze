//! The doze home's files, deleted: looked at once more first, for something may have started since the yes, and of the data
//! only what the yes was given for.

use super::files::{self, Files};
use super::run::{Run, Stop};
use super::steps::{Step, Steps};
use super::{app, found};
use doze_doctor::others;
use doze_os::fs::shown;
use std::path::{Path, PathBuf};

impl Run<'_, '_> {
    /// Doze's folder, but what is still needed, and the data when it was asked for.
    pub(super) fn files(&mut self, steps: &Steps) -> Result<(), Stop> {
        if !steps.has(Step::Files) && !steps.has(Step::Data) {
            return Ok(());
        }
        self.go_on()?;
        let home = self.ctx.home.clone();
        if self.running {
            self.fail(
                Step::Files,
                format!("{} is still in use", shown(&home)),
                "it goes once nothing of doze runs",
            );
            return Ok(());
        }
        let found = found::look(self.ctx, self.delete_data);
        let running = found.running();
        // The app that opens now waits, and goes when it finds its folder gone.
        let app = app::hold(&home);
        if !running.is_empty() || app.is_err() {
            let who = if running.is_empty() {
                "the Doze app".to_owned()
            } else {
                running.join(", ")
            };
            self.fail(
                Step::Files,
                format!("{} is still in use: {who}", shown(&home)),
                "stop it first: its files stay until then",
            );
            return Ok(());
        }
        // Windows removes no folder with an open file in it.
        let app = app.ok().flatten().filter(|_| cfg!(unix));
        let now = found.files_now(&home, &self.agreed);
        let left = files::remove_made(&home, &now.made);
        if left.is_empty() && !now.made.is_empty() {
            self.say("doze's own files are gone");
        }
        self.not_deleted(left);
        if self.delete_data {
            self.go_on()?;
            self.data(&found, &now, &home);
        }
        // What the data was in is empty now, and what is not doze's may have come meanwhile.
        let last = found.files_now(&home, &self.agreed);
        let left = files::remove_made(&home, &last.made);
        self.not_deleted(left);
        if !self.delete_data || !found.own {
            let new = last.unknown.into_iter();
            self.came = new.filter(|at| !self.agreed.unknown.contains(at)).collect();
        }
        files::remove_empty(&home);
        drop(app);
        Ok(())
    }

    /// The data that a yes was given for, and none that is new since.
    fn data(&mut self, found: &found::Found, now: &Files, home: &Path) {
        let before = self.failed.len();
        let elsewhere = now.elsewhere(home);
        let mut any = false;
        if let Some(at) = &now.projects {
            any = true;
            let r = files::remove_projects(at, &self.agreed.each_project);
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
        // Of a folder somebody named as doze's home, what is not doze's is never doze's to delete.
        let unknown = now.unknown.iter().filter(|_| found.own);
        for at in now.engine.iter().chain(unknown) {
            any = true;
            if agreed.contains(at) {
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
