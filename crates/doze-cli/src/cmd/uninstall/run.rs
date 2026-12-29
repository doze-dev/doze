//! The steps, done. One that fails does not stop the others: it is kept for the end. Nothing a second run would need goes
//! while something is left: the records of what was not undone, and the program itself.

use super::daemons::Unplaced;
use super::delete;
use super::files::{self, Files};
use super::found::{self, Found, Stack};
use super::programs::Remover;
use super::root::{self, Went};
use super::steps::{Step, Steps, engine_data_goes, program, steps};
use super::words::{Failed, Report};
use super::{app, words};
use crate::cmd::{containers, down};
use crate::ctx::{Ctx, Refused};
use crate::diag::{Diagnostic, ids};
use crate::machine;
use crate::output::{Done, Mode, Outcome};
use crate::view::View;
use doze_containers_cli::leaving as engine;
use doze_os::copying;
use doze_os::fs::{Lock, shown};
use doze_os::interrupt::Interrupt;
use std::path::PathBuf;
use std::time::Instant;

/// How the steps ended before the last.
pub(super) enum Stop {
    /// Ctrl-C.
    Interrupted,
    /// The password was not given: nothing was done as root.
    Declined(Diagnostic),
}

pub(super) struct Run<'r, 'c> {
    pub(super) ctx: &'r mut Ctx<'c>,
    mode: &'r Mode,
    pub(super) delete_data: bool,
    /// What was in the home when the yes was given: of the data, only that goes.
    pub(super) agreed: Files,
    interrupt: Interrupt,
    pub(super) failed: Vec<Failed>,
    /// No backup and no restore begins while it is held.
    pub(super) alone: Option<Lock>,
    /// Something of doze's still runs: what it uses stays.
    pub(super) running: bool,
    /// What is not doze's in the home and was not there when the yes was given: it stays, and is said.
    pub(super) came: Vec<PathBuf>,
    /// What is gone by now, for one that is stopped here.
    gone: Vec<String>,
}

pub(crate) fn run(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    (found, agreed): (Found, Files),
    mut steps: Steps,
    delete_data: bool,
) -> Outcome {
    // A home with nothing of doze's in it is not written to.
    let alone = match agreed == Files::default() {
        true => None,
        false => {
            let held = copying::leave(&ctx.home).map_err(|e| words::unwritable(&ctx.home, &e))?;
            Some(held.ok_or_else(|| {
                let who = "a backup, a restore or another uninstall is under way".to_owned();
                let fix = "wait until it is done".to_owned();
                words::unplaced(&Unplaced { who, fix })
            })?)
        }
    };
    let interrupt = ctx.host.watch_interrupt();
    let mut r = Run {
        ctx,
        mode,
        delete_data,
        agreed,
        interrupt,
        alone,
        failed: Vec::new(),
        running: false,
        came: Vec::new(),
        gone: Vec::new(),
    };
    let stopped = r.all(found, &steps).err();
    let failed = std::mem::take(&mut r.failed);
    let gone = words::gone(&r.gone);
    for at in std::mem::take(&mut r.came) {
        steps.came(&at);
    }
    let report = Report::done(steps, failed, stopped.is_none(), ctx.person());
    let problem = match stopped {
        Some(Stop::Interrupted) => Some(
            Diagnostic::new(ids::INTERRUPTED, "stopped before the end")
                .note(gone)
                .fix(format!(
                    "{} takes away what is left",
                    words::command(delete_data)
                )),
        ),
        Some(Stop::Declined(d)) => Some(d.note(gone)),
        None => words::problem(&report.failed, delete_data),
    };
    Ok(Done {
        view: View::Uninstalled(Box::new(report)),
        problem,
    })
}

impl Run<'_, '_> {
    /// Every step in its order.
    fn all(&mut self, found: Found, steps: &Steps) -> Result<(), Stop> {
        self.quit(steps)?;
        self.projects(&found)?;
        // What began while the password was waited for uses the engine too: nothing more goes.
        let found = match self.rooted(found, steps)? {
            Some(now) => now,
            None => found::look(self.ctx, self.delete_data),
        };
        if self.in_use(&found.running()) {
            return Ok(());
        }
        self.engine(&found, steps)?;
        self.context(&found, steps)?;
        self.login(&found, steps)?;
        self.files(steps)?;
        self.programs(steps)
    }

    pub(super) fn say(&mut self, line: &str) {
        self.gone.push(line.to_owned());
        if !self.mode.json && !self.mode.quiet {
            let mark = self.mode.err().ok("✓").into_owned();
            let line = doze_os::fs::plain(line);
            let _ = writeln!(self.ctx.err, "{mark} {line}");
        }
    }

    pub(super) fn fail(&mut self, step: Step, why: impl Into<String>, fix: impl Into<String>) {
        self.failed.push(Failed {
            step,
            why: why.into(),
            fix: fix.into(),
        });
    }

    /// Whether to go on to the next step.
    pub(super) fn go_on(&self) -> Result<(), Stop> {
        if self.ctx.host.stopped(&self.interrupt) {
            return Err(Stop::Interrupted);
        }
        Ok(())
    }

    fn quit(&mut self, steps: &Steps) -> Result<(), Stop> {
        if !steps.has(Step::QuitApp) {
            return Ok(());
        }
        self.go_on()?;
        if app::quit(self.ctx) {
            self.say("the Doze app has quit");
        } else {
            self.running = true;
            self.fail(
                Step::QuitApp,
                "the Doze app is still open",
                "quit it from its menu",
            );
        }
        Ok(())
    }

    fn projects(&mut self, found: &Found) -> Result<(), Stop> {
        for p in &found.stacks {
            self.go_on()?;
            let who = p.said();
            match self.down(p) {
                Ok(()) => self.say(&format!("{who} is down")),
                Err(why) => {
                    self.running = true;
                    self.fail(
                        Step::Projects,
                        format!("{who} is still running: {why}"),
                        "run doze down in its folder",
                    );
                }
            }
        }
        Ok(())
    }

    /// Takes one down as `doze down` does.
    fn down(&mut self, p: &Stack) -> Result<(), String> {
        match down::identify(&p.key) {
            Some(pid) => {
                if !down::stop(&p.key, pid, &mut down::on(self.ctx)).map_err(|d| d.message)? {
                    return Err(format!("its daemon (pid {pid}) is another user's"));
                }
            }
            None => {
                let err = &mut *self.ctx.err;
                let mut say = |line: String| {
                    let _ = writeln!(err, "{line}");
                };
                doze_daemon::stop_leftovers(p.key.dir(), &mut say)?;
            }
        }
        down::clear(&down::leftovers(&p.key));
        // Asked for by a person: a doze that is installed again does not bring it back.
        if matches!(doze_projects::load(p.key.dir()), Ok(Some(_))) {
            let _ = doze_projects::update(p.key.dir(), doze_projects::Project::ended_by_person);
        }
        Ok(())
    }

    /// What needs the password, then the machine looked at again: what is still there did not go. `None`: nothing did.
    fn rooted(&mut self, found: Found, steps: &Steps) -> Result<Option<Found>, Stop> {
        let plan = match root::plan(self.ctx, &found, self.failed.is_empty(), !self.running) {
            Ok(plan) => plan,
            Err(e) => {
                self.fail(Step::Names, e.to_string(), "doze dns-setup --uninstall");
                None
            }
        };
        if let Some(stuck) = found.engine.engine.as_ref().and_then(|e| e.stuck.as_ref()) {
            let fix = stuck.fix.clone().unwrap_or_default();
            self.fail(Step::Engine, stuck.message.clone(), fix);
        }
        let Some(plan) = plan else {
            return Ok(None);
        };
        self.go_on()?;
        // On a Mac the person's part, which ends the trust, comes before root's.
        let trusted = !plan.as_user_before.is_empty() && found.machine.setup.home_remains().1;
        let why = match root::run(self.ctx, &plan) {
            Went::Well => String::new(),
            Went::Declined(r) => {
                if trusted && !found.machine.setup.home_remains().1 {
                    self.say("this computer no longer trusts doze's certificate");
                }
                let again = words::command(self.delete_data);
                let fix = match r {
                    Refused::Unsupported => format!("run {again} in a terminal"),
                    _ => format!("{again} takes away what is left"),
                };
                return Err(Stop::Declined(machine::refused(&r, &plan).fix(fix)));
            }
            Went::Badly(why) => why,
        };
        let now = self.settled(&found, why.is_empty());
        let still = steps_of(&now, self.ctx, self.delete_data);
        if found.names_go() && !still.has(Step::Names) {
            delete::forget(&now);
        }
        self.came_of(steps, (&found, &now), (&still, &why));
        if engine_data_goes(&now, self.delete_data) {
            let why = if why.is_empty() {
                "the engine's data is still there".to_owned()
            } else {
                why
            };
            self.fail(Step::Data, why, "");
        }
        Ok(Some(now))
    }

    /// Says of each of root's steps whether it went, by what is `still` here; `why` is what root's script said.
    fn came_of(
        &mut self,
        steps: &Steps,
        (found, now): (&Found, &Found),
        (still, why): (&Steps, &str),
    ) {
        let group = root::engine_stays(found);
        let engine_gone = if group {
            "you are out of the doze-containers group"
        } else {
            "the container engine is gone"
        };
        for (step, said) in [
            (Step::Socket, "Docker's place is given back"),
            (Step::Engine, engine_gone),
            (Step::Names, "the .doze names are off this computer"),
            (Step::Link, "the link on your PATH is gone"),
        ] {
            // The engine of a Mac is the person's to take off, next.
            let theirs = step == Step::Engine && cfg!(target_os = "macos");
            if !steps.has(step) || theirs || self.failed.iter().any(|f| f.step == step) {
                continue;
            }
            if !still.has(step) {
                self.say(said);
            } else if step != Step::Link || self.failed.is_empty() {
                let what = match step {
                    Step::Names => now.names_left(),
                    Step::Engine if group => "your place in the doze-containers group".to_owned(),
                    Step::Engine => "the container engine".to_owned(),
                    Step::Socket => "doze as Docker's default".to_owned(),
                    _ => "the link on your PATH".to_owned(),
                };
                let mut said = format!("still here: {what}");
                if !why.is_empty() {
                    said.push_str(&format!(" ({why})"));
                }
                let fix = if step == Step::Engine && group {
                    "sudo gpasswd -d $USER doze-containers"
                } else {
                    words::by_hand(step)
                };
                self.fail(step, said, fix);
            }
        }
    }

    /// The machine after root's script. macOS says for a moment more that a certificate is trusted.
    fn settled(&self, before: &Found, well: bool) -> Found {
        let start = Instant::now();
        loop {
            let now = found::look(self.ctx, self.delete_data);
            let waits = well && before.names_go() && now.names_go();
            if !waits || start.elapsed() >= self.ctx.host.settle() {
                return now;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }

    /// The engine of a Mac.
    fn engine(&mut self, found: &Found, steps: &Steps) -> Result<(), Stop> {
        let engine = found.engine.engine.as_ref();
        // Why it cannot is said already.
        let stuck = engine.is_some_and(|e| e.stuck.is_some());
        if !cfg!(target_os = "macos")
            || !steps.has(Step::Engine)
            || stuck
            || root::engine_stays(found)
        {
            return Ok(());
        }
        self.go_on()?;
        match containers::take_off(self.ctx) {
            Ok(()) => self.say("the container engine is gone"),
            Err(p) => self.fail(Step::Engine, p.message, words::by_hand(Step::Engine)),
        }
        Ok(())
    }

    fn context(&mut self, found: &Found, steps: &Steps) -> Result<(), Stop> {
        let yours = found.engine.engine.as_ref().is_some_and(|e| e.still_yours);
        let Some(folder) = found
            .engine
            .context
            .as_ref()
            .filter(|_| !found.engine.context_in_use && found.engine.context_untold.is_none())
            .filter(|_| !yours && steps.has(Step::Context))
        else {
            return Ok(());
        };
        self.go_on()?;
        match engine::drop_context(folder) {
            Ok(()) => self.say("the Docker context is gone"),
            Err(e) => self.fail(
                Step::Context,
                format!("{}: {e}", shown(folder)),
                words::by_hand(Step::Context),
            ),
        }
        Ok(())
    }

    fn login(&mut self, found: &Found, steps: &Steps) -> Result<(), Stop> {
        if !steps.has(Step::Login) {
            return Ok(());
        }
        self.go_on()?;
        let app = found.login.app.iter();
        let app = app.map(|at| (at.as_path(), std::fs::remove_file(at)));
        let after = found
            .login
            .after_restart
            .iter()
            .map(|i| (i.file(), i.remove()));
        let mut all = true;
        for (at, gone) in app.chain(after) {
            if let Err(e) = gone {
                all = false;
                self.fail(
                    Step::Login,
                    format!("{}: {e}", shown(at)),
                    format!("delete {}", shown(at)),
                );
            }
        }
        if all {
            self.say("doze no longer starts at login");
        }
        Ok(())
    }

    /// The app and the program, last: until all the rest is gone they are what finishes it.
    fn programs(&mut self, steps: &Steps) -> Result<(), Stop> {
        let found = found::look(self.ctx, self.delete_data);
        // Whatever is still here and nobody said why: doze stays to finish it.
        for g in steps_of(&found, self.ctx, self.delete_data).goes {
            let last = matches!(g.step, Step::App | Step::Program);
            // An empty folder that will not go (a disk of its own) holds nothing back.
            let empty = g.step == Step::Files && !files::has_files(&self.ctx.home);
            if !last && !empty && self.failed.is_empty() {
                self.fail(g.step, format!("{} is still here", g.what), "");
            }
        }
        for p in found.programs.iter().filter(|p| p.by == Remover::Doze) {
            self.go_on()?;
            if !self.failed.is_empty() {
                return Ok(());
            }
            if !steps.goes.contains(&program(&found, p)) {
                let why = format!("{} is new since you were asked, and stays", shown(&p.at));
                self.fail(Step::Program, why, "");
                continue;
            }
            let left = files::remove([&p.at]);
            match left.into_iter().next() {
                None => self.say(&format!("{} is gone", p.what)),
                Some((at, e)) => self.fail(
                    Step::Program,
                    format!("{}: {e}", shown(&at)),
                    format!("delete {}", shown(&at)),
                ),
            }
        }
        Ok(())
    }
}

fn steps_of(found: &Found, ctx: &Ctx<'_>, delete_data: bool) -> Steps {
    steps(found, &ctx.home, delete_data)
}
