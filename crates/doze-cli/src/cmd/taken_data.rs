//! What is done with the data in the state folder of a project whose folder was moved, once a person said it
//! ([`super::moved_folder`] asks) and every other question of `doze up` is answered: a no to any of them has changed
//! nothing. Data that was taken over goes back with `doze up --give-data-back`, for one who took another project's.
//!
//! | | the state folder it was in | the one of this project |
//! |---|---|---|
//! | taken over | is moved to this project's | is set aside first, `<name>.replaced-<time>` |
//! | given back | has it again, with the record it had | is what was set aside, or nothing |
//!
//! The containers of a stack keep their data in the containers engine, under the stack's name. Where doze.hcl has another
//! name now, the one they know is written there first ([`super::stack_line`]), or they would start empty; given back, it is
//! taken out again.
//!
//! Folders are renamed, nothing is copied or deleted, and the record in the moved one says where it was
//! ([`doze_projects::moved::Taken`]). Stopped half way it goes on with the same command ([`doze_projects::half_way`]).

use crate::cmd::down;
use crate::cmd::first_start_waits;
use crate::cmd::moved_folder::has_containers;
use crate::cmd::stack_line::{self, Change};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::plan::{Op, Plan as Steps};
use crate::stack::{self, Stack};
use doze_config::Config;
use doze_daemon::ctl::{RunDir, StackLock, Waited};
use doze_daemon::places;
use doze_projects::half_way::{self, Kind, Of, Plan, RealDisk};
use doze_projects::moved::{self, Taken, Wrote};
use doze_projects::moves::Held;
use doze_projects::{Project, StackKey};
use std::path::{Path, PathBuf};

/// What becomes of the data in the old state folder.
#[derive(Debug)]
pub(crate) enum Decided {
    /// There is none, or nobody was there to say it.
    Nothing,
    /// With the change to doze.hcl that it takes, if any.
    Take(Box<Project>, Option<Box<Change>>),
    /// It stays in these folders.
    Leave(Vec<PathBuf>),
    GiveBack(Box<Taken>, Option<Box<Change>>),
    /// What an earlier command was stopped in the middle of.
    GoOn(Box<Plan>),
}

impl Decided {
    /// The name that the stack gets with it; `None`: it keeps its own.
    fn name(&self) -> Option<&str> {
        match self {
            Decided::Take(_, change) | Decided::GiveBack(_, change) => {
                change.as_ref().map(|c| c.name.as_str())
            }
            Decided::GoOn(plan) => plan.line().map(|_| plan.stack()),
            Decided::Nothing | Decided::Leave(_) => None,
        }
    }

    /// `--dry-run`: its steps, before all others.
    pub(crate) fn steps(&self, ctx: &Ctx<'_>, steps: &mut Steps, stack: &str) {
        let shown = |dir: &Path| doze_os::fs::shown(dir).to_string();
        let file = |file: &Path| crate::project::shown(file, &ctx.cwd);
        let (what, detail, line) = match self {
            Decided::Nothing | Decided::Leave(_) => return,
            Decided::Take(old, change) => {
                let line = change.as_ref().map(|c| {
                    let writes =
                        format!("write {} in {}", stack_line::line(&c.name), file(&c.file));
                    (
                        writes,
                        "the name that its containers keep their data under".to_owned(),
                    )
                });
                let detail = format!("from {}; what is here is kept beside it", shown(old.dir()));
                ("take over the data", detail, line)
            }
            Decided::GiveBack(taken, change) => {
                let line = change.as_ref().map(|c| {
                    let was = match &c.wrote.before {
                        Some(before) => format!("write stack = {before} in {}", file(&c.file)),
                        None => format!(
                            "take {} out of {}",
                            stack_line::line(&c.wrote.name),
                            file(&c.file)
                        ),
                    };
                    (was, "as it was before".to_owned())
                });
                (
                    "give the data back",
                    format!("to {}", shown(&taken.state)),
                    line,
                )
            }
            Decided::GoOn(plan) => {
                let line = plan.line().map(|(at, _)| {
                    let what = format!("change the stack's name in {}", file(at));
                    (what, format!("it is {stack} then"))
                });
                ("go on moving the data", plan.places(), line)
            }
        };
        if let Some((what, detail)) = line {
            steps.step_first(stack, Op::Do, what, detail);
        }
        steps.step_first(stack, Op::Do, what, detail);
    }

    /// `cfg` with the name that the stack has then: what is asked, or said, from here on is about that one.
    pub(crate) fn named(&self, mut cfg: Config) -> Config {
        if let Some(name) = self.name() {
            name.clone_into(&mut cfg.stack_name);
        }
        cfg
    }

    /// `cfg` with the state folder that the stack would start with: the next questions are about what is noted there.
    pub(crate) fn starts_with(&self, cfg: &Config) -> Config {
        let dir = match self {
            Decided::Nothing | Decided::Leave(_) => None,
            Decided::Take(old, _) => Some(old.dir().to_path_buf()),
            // Without any, one that is not there.
            Decided::GiveBack(t, _) => Some(t.aside.clone().unwrap_or_else(|| t.state.clone())),
            Decided::GoOn(plan) => Some(plan.starts_with()),
        };
        let mut cfg = cfg.clone();
        if let Some(dir) = dir {
            cfg.data_dir = dir.to_string_lossy().into_owned();
        }
        cfg
    }

    /// Does it. `cfg` has the name of [`Self::named`]; `Some`: doze.hcl was changed, and says this now.
    ///
    /// # Errors
    /// What stood in the way.
    pub(crate) fn act(
        self,
        ctx: &mut Ctx<'_>,
        stack: &Stack,
        cfg: &Config,
    ) -> Result<Option<Config>, Diagnostic> {
        let changes = self.name().is_some();
        self.done(ctx, stack, cfg)?;
        changes
            .then(|| stack.loader.shape(&stack.project))
            .transpose()
    }

    fn done(self, ctx: &mut Ctx<'_>, stack: &Stack, cfg: &Config) -> Result<(), Diagnostic> {
        match self {
            Decided::Nothing => Ok(()),
            Decided::Take(old, change) => take_over(ctx, stack, cfg, (&old, change)),
            Decided::Leave(old) if old.is_empty() => Ok(()),
            Decided::Leave(old) => note(ctx, cfg, |p| {
                old.iter().for_each(|old| moved::note_left(p, old));
            }),
            Decided::GiveBack(taken, change) => give_back(ctx, stack, cfg, (*taken, change)),
            Decided::GoOn(plan) => {
                let lock = stack::lock(ctx, stack)?;
                match left(here(cfg))? {
                    Some(now) if now == *plan => {
                        still_free(ctx, cfg, &plan)?;
                        carry_out(ctx, cfg, &plan, lock)
                    }
                    _ => Err(meanwhile()),
                }
            }
        }
    }
}

/// Nothing was moved, because of `why`.
fn refused(kind: Kind) -> impl Fn(String) -> Diagnostic {
    move |why| {
        Diagnostic::new(ids::DAEMON_REFUSED, why)
            .note("nothing was moved, and nothing was started")
            .fix(format!("doze up {}, once that is clear", kind.flag()))
    }
}

/// Waits for another command that moves data of the project with the state folder `dir` now.
///
/// # Errors
/// There was one: what was read of the project before is not so any more.
pub(crate) fn nobody_moves(ctx: &mut Ctx<'_>, dir: &Path) -> Result<(), Diagnostic> {
    if !half_way::is_moving(dir) {
        return Ok(());
    }
    let _ = writeln!(ctx.err, "{}…", Waited::now(&RunDir::of(dir)));
    wait_for(dir)?;
    Err(meanwhile())
}

/// Waits until nobody moves data of the project with the state folder `dir`.
///
/// # Errors
/// They are at it for too long.
pub(crate) fn wait_for(dir: &Path) -> Result<(), Diagnostic> {
    half_way::wait_for(dir).map_err(|e| {
        Diagnostic::new(ids::DAEMON_REFUSED, e.to_string())
            .note("nothing was started")
            .fix("the same command, once that is done")
    })
}

/// Between the look that the answer is about and the stack's lock another command did it.
fn meanwhile() -> Diagnostic {
    let what =
        "another doze moved data of this stack meanwhile, so what was asked is not so any more";
    Diagnostic::new(ids::DAEMON_REFUSED, what)
        .note("nothing was moved, and nothing was started")
        .fix("doze up, which looks again")
}

/// How a person drops `plan`, written in `file`, of which nothing has moved.
fn dropped(plan: &Plan, file: &Path) -> String {
    let shown = doze_os::fs::shown;
    let line = plan.line().map(|(file, wrote)| match plan.kind {
        Kind::Take => format!(
            "take {} out of {} if it says that, for it goes with that data, ",
            stack_line::line(&wrote.name),
            shown(file)
        ),
        Kind::GiveBack => format!(
            "write {} in {} if it does not say that, ",
            stack_line::line(&wrote.name),
            shown(file)
        ),
    });
    format!(
        "{}delete {}, which only says what was planned",
        line.unwrap_or_default(),
        shown(file)
    )
}

/// Refuses to go on with a take of which nothing has moved yet, where the data or its name became another's since it was
/// asked for. `cfg` has the name.
///
/// # Errors
/// [`free`]'s, with the way out that there is while the plan is written down.
pub(crate) fn still_free(ctx: &Ctx<'_>, cfg: &Config, plan: &Plan) -> Result<(), Diagnostic> {
    if plan.kind != Kind::Take || plan.has_moved() {
        return Ok(());
    }
    let Some(old) = doze_projects::load(plan.old()).ok().flatten() else {
        // It is gone, which [`carry_out`] says.
        return Ok(());
    };
    let without = format!("{}, and doze up --start-empty", dropped(plan, &plan.file()));
    free_or(ctx, cfg, (&old, plan.line().is_some()), &without)
}

/// The project's data is half way: no command but the one that goes on starts it.
fn half_done(plan: &Plan, what: String) -> Diagnostic {
    if let Some((gone, file)) = plan.hopeless() {
        let shown = doze_os::fs::shown;
        let why = format!(
            "nothing was moved, and {}, which was to be, is not there any more: that cannot go on",
            shown(&gone)
        );
        return Diagnostic::new(ids::DAEMON_REFUSED, what)
            .note(why)
            .fix(format!("{}, then doze up", dropped(plan, &file)));
    }
    let mut d = Diagnostic::new(ids::DAEMON_REFUSED, what).note(plan.places());
    if let Some((file, _)) = plan.line() {
        d = d.note(format!(
            "the stack's name in {} goes with the data, and may be changed already",
            doze_os::fs::shown(file)
        ));
    }
    d.note("nothing is deleted, and nothing was started")
        .fix(format!("doze up {}, which goes on", plan.kind.flag()))
}

/// What a command that was stopped has left to do for the project with the state folder `dir`.
///
/// # Errors
/// That is there and does not read.
pub(crate) fn left(dir: &Path) -> Result<Option<Plan>, Diagnostic> {
    Plan::of(dir).map_err(|why| {
        let what = "doze was stopped while it moved data of this stack, and what it wrote down of that does not read";
        Diagnostic::new(ids::HOME_UNUSABLE, format!("{what} ({why})"))
            .note("it says which state folders were on their way; nothing was started")
    })
}

/// Refuses to start the project with the state folder `dir` while its data is half way.
///
/// # Errors
/// It is.
pub(crate) fn whole(dir: &Path) -> Result<(), Diagnostic> {
    match left(dir)? {
        Some(plan) => Err(half_done(
            &plan,
            "doze was stopped while it moved data of this stack".to_owned(),
        )),
        None => Ok(()),
    }
}

/// Moves the old state folder to where this project's is looked for; what still runs from it is stopped as `doze down`
/// stops it.
fn take_over(
    ctx: &mut Ctx<'_>,
    stack: &Stack,
    cfg: &Config,
    (old, change): (&Project, Option<Box<Change>>),
) -> Result<(), Diagnostic> {
    let from = StackKey::new(old.dir());
    let refused = refused(Kind::Take);
    let lock = stack::lock(ctx, stack)?;
    // Before anything: taken twice, what the first one took would be set aside, and the stack would start empty.
    whole(here(cfg))?;
    if moved::taken(here(cfg)).is_some() || !from.record().exists() {
        return Err(meanwhile());
    }
    let mut say = |waited: &Waited| {
        let _ = writeln!(ctx.err, "{waited}, whose data is taken…");
    };
    let there = StackLock::take_there(&RunDir::of(from.dir()), &mut say)
        .map_err(|e| refused(format!("the lock of {}: {e}", from.dir().display())))?;
    // Another project may have waited for the same data.
    let Some(there) = there.filter(|_| from.record().exists()) else {
        return Err(meanwhile());
    };
    let config = config_of(ctx, cfg);
    // As it is now: who started there since the question has it.
    let now = doze_projects::load(from.dir()).ok().flatten();
    free(ctx, cfg, (now.as_ref().unwrap_or(old), change.is_some()))?;
    if let Some(pid) = down::identify(&from) {
        let there = doze_control::Client::socket(from.socket()).dial();
        let cut = there.and_then(|c| Ok(first_start_waits::cut_by_a_stop(&c, &c.snapshot()?)));
        if let Some(c) = cut.unwrap_or_default().first() {
            return Err(refused(format!(
                "that would cut the first start of {} there ({}): wait for it, or `doze down` there first",
                c.name, c.why
            )));
        }
        if !down::stop(&from, pid, &mut down::on(ctx))? {
            return Err(refused(format!("its daemon (pid {pid}) is another user's")));
        }
        down::clear(&down::leftovers(&from));
    }
    later_notes(cfg, &old.name, from.dir()).map_err(&refused)?;
    let plan = Plan::take(old, of(cfg, &config, &cfg.stack())).having(change.map(|c| line_of(*c)));
    drop(there);
    carry_out(ctx, cfg, &plan, lock)
}

fn line_of(change: Change) -> (PathBuf, Wrote) {
    (change.file, change.wrote)
}

/// Refuses to take over `old`, whose data another project uses at this moment, or with a name (`renames`: doze.hcl gets it
/// with the data) that is another's by now: both have their own ways to say so to a start, which comes too late, with
/// everything moved. `cfg` has the name.
///
/// # Errors
/// Whose it is, and what to do. Nothing was changed.
pub(crate) fn free(ctx: &Ctx<'_>, cfg: &Config, of: (&Project, bool)) -> Result<(), Diagnostic> {
    free_or(ctx, cfg, of, "doze up --start-empty")
}

/// [`free`]; `without`: what starts the stack without the data.
fn free_or(
    ctx: &Ctx<'_>,
    cfg: &Config,
    (old, renames): (&Project, bool),
    without: &str,
) -> Result<(), Diagnostic> {
    let shown = doze_os::fs::shown;
    let said = |what: String| {
        Diagnostic::new(ids::DAEMON_REFUSED, what)
            .note("nothing was moved, and nothing was started")
    };
    let its = Path::new(&old.config);
    let its = its.parent().unwrap_or(its);
    let runs = || down::identify(&StackKey::new(old.dir())).is_some();
    if moved::is_anothers_now(old, &config_of(ctx, cfg)) && runs() {
        return Err(said(format!(
            "another project uses that data now, and runs: the one in {}",
            shown(its)
        ))
        .note("taken over, it would start without that data")
        .fix(format!(
            "doze down in {}, then doze up --take-data here; or {without} starts without it",
            shown(its)
        )));
    }
    let name = cfg.stack();
    let mut then = cfg.clone();
    then.data_dir = old.dir().to_string_lossy().into_owned();
    let twin = crate::cmd::twin::running(&ctx.home, &then, &[here(cfg), old.dir()]);
    let held = || doze_daemon::container::holder(&then, old.dir(), renames);
    let (whose, how, must_run) = match twin {
        Some((dir, both)) if !renames => {
            let dirs = (dir.as_path(), Path::new(&cfg.dir));
            return Err(crate::cmd::twin::said(&name, dirs, &both).note("nothing was moved"));
        }
        Some((dir, _)) => {
            let how = format!(
                "the project in {}, which runs, has the same stack name, {name},",
                shown(&dir)
            );
            (dir, how, true)
        }
        None => match held() {
            Some(h) => (h.folder, h.has, h.must_run),
            None => return Ok(()),
        },
    };
    let what = match renames {
        true => format!(
            "the data goes with the stack name {name}, which its containers keep theirs under, and that is another project's by now"
        ),
        false => {
            format!("the stack name {name} is another project's by now, and so are its containers")
        }
    };
    let start = match must_run {
        true => ", start it once with doze up",
        false => "",
    };
    Err(said(what)
        .note(format!("{how} and the two would have one set of containers"))
        .fix(format!(
            "give the project in {} another `stack` in its doze.hcl{start}, then doze up --take-data here; or {without} starts without the data",
            shown(&whose)
        )))
}

/// The name that the containers of this project kept data under while it had what is set aside in `aside`, when that is
/// another than `cfg` has now: a person does not see that data any more, and it is there.
fn also_under(cfg: &Config, aside: &Path) -> Option<String> {
    let mut then = cfg.clone();
    then.data_dir = aside.to_string_lossy().into_owned();
    let ran_as = doze_projects::load(aside).ok().flatten()?.name;
    places::kept_under(&RunDir::of(aside), &then, &ran_as)
        .ok()
        .flatten()
}

/// What [`take_over`] moved, back where it was, and what it set aside here again.
fn give_back(
    ctx: &mut Ctx<'_>,
    stack: &Stack,
    cfg: &Config,
    (taken, change): (Taken, Option<Box<Change>>),
) -> Result<(), Diagnostic> {
    let lock = stack::lock(ctx, stack)?;
    whole(here(cfg))?;
    if moved::taken(here(cfg)).as_ref() != Some(&taken) {
        return Err(meanwhile());
    }
    if let Some(aside) = taken.aside.as_deref().filter(|a| a.is_dir()) {
        let was = doze_projects::load(aside).ok().flatten();
        later_notes(cfg, &was.unwrap_or_default().name, aside).map_err(refused(Kind::GiveBack))?;
    }
    let config = config_of(ctx, cfg);
    let plan =
        Plan::give_back(taken, of(cfg, &config, &cfg.stack())).having(change.map(|c| line_of(*c)));
    carry_out(ctx, cfg, &plan, lock)
}

/// The project's state folder.
fn here(cfg: &Config) -> &Path {
    Path::new(&cfg.data_dir)
}

fn of<'a>(cfg: &'a Config, config: &'a Path, stack: &'a str) -> Of<'a> {
    Of {
        dir: here(cfg),
        config,
        stack,
    }
}

/// Does what is left of `plan`, with the stack's `lock` held, and says what became of the data.
fn carry_out(
    ctx: &mut Ctx<'_>,
    cfg: &Config,
    plan: &Plan,
    lock: StackLock,
) -> Result<(), Diagnostic> {
    let half = |why: String| match (plan.has_moved(), plan.hopeless()) {
        (true, _) => half_done(plan, format!("the data is only half moved: {why}")),
        (false, Some(_)) => half_done(plan, why),
        (false, None) => refused(plan.kind)(why),
    };
    for dir in plan.folders() {
        doze_daemon::stop_leftovers(&dir, &mut down::on(ctx)).map_err(&half)?;
    }
    let _held = plan
        .run(&RealDisk(stack_line::put), &[here(cfg)], Held::given(lock))
        .map_err(|stopped| match stopped.meanwhile {
            true => meanwhile(),
            false => half(stopped.why),
        })?;
    if let Some(line) = stack_line::said(ctx, plan) {
        let _ = writeln!(ctx.err, "{line}");
    }
    let shown = doze_os::fs::shown;
    let old = shown(plan.old());
    let _ = match (plan.kind, plan.aside()) {
        (Kind::Take, aside) => {
            let kept = aside.map_or_else(String::new, |a| {
                format!("; what was here is kept in {}", shown(a))
            });
            writeln!(
                ctx.err,
                "took over what this project kept in {old}{kept}. If that was another project's data: doze down, then doze up --give-data-back puts it back"
            )
            .and_then(|()| match aside.and_then(|a| also_under(cfg, a)) {
                Some(name) => writeln!(
                    ctx.err,
                    "What its containers kept here meanwhile, as the stack {name}, stays under that name, and so do its backups: the same way back brings the project to them again"
                ),
                None => Ok(()),
            })
        }
        (Kind::GiveBack, aside) => {
            let had = match aside {
                Some(_) if plan.has_own() => "what was here before".to_owned(),
                Some(a) => format!(
                    "nothing: what was here before is not in {} any more",
                    shown(a)
                ),
                None => "nothing: there was no data here before".to_owned(),
            };
            // They keep theirs under the stack's name, which is what it was.
            let stay = plan.line().is_none() && has_containers(cfg);
            let (what, stay) = match stay {
                false => ("The stack starts", String::new()),
                true => (
                    "Its apps, services and modules start",
                    format!(
                        "; its containers go on with the data they have, which is kept under the stack's name, {}",
                        cfg.stack()
                    ),
                ),
            };
            writeln!(
                ctx.err,
                "put the data back in {old}. {what} with {had}{stay}"
            )
        }
    };
    Ok(())
}

/// The state folder `of`, of a stack called `stack`, takes the place of this project's: what is noted here of the same
/// containers, by a later run, goes with it.
fn later_notes(cfg: &Config, stack: &str, of: &Path) -> Result<(), String> {
    let here = here(cfg);
    let ran_as = doze_projects::load(here).ok().flatten().map(|p| p.name);
    match ran_as.is_some_and(|name| name == stack) {
        true => doze_daemon::container::latest::keep(here, of),
        false => Ok(()),
    }
}

/// Where doze.hcl is, also when the folder was named.
pub(crate) fn config_of(ctx: &Ctx<'_>, cfg: &Config) -> PathBuf {
    doze_projects::file_of(&told(ctx, cfg))
}

/// The doze.hcl or the folder that the command was told.
fn told(ctx: &Ctx<'_>, cfg: &Config) -> PathBuf {
    doze_config::paths::clean(&ctx.cwd.join(&cfg.path))
}

/// Writes the project's record with where it is now, and `change`.
pub(crate) fn note(
    ctx: &Ctx<'_>,
    cfg: &Config,
    change: impl FnOnce(&mut Project),
) -> Result<(), Diagnostic> {
    let told = told(ctx, cfg);
    doze_projects::update(here(cfg), |p| {
        p.is_at(&told);
        p.name = cfg.stack();
        change(p);
    })
    .map_err(unwritten)
}

/// Before a daemon starts, whichever command starts it: the record says which folder the data is of from its first moment.
pub(crate) fn remember_folder(ctx: &mut Ctx<'_>, cfg: &Config) {
    if let Err(e) = note(ctx, cfg, |_| {}) {
        let _ = writeln!(ctx.err, "{}", e.message);
    }
}

fn unwritten(e: doze_projects::Error) -> Diagnostic {
    let what = format!("could not write down which data the stack starts with: {e}");
    Diagnostic::new(ids::HOME_UNUSABLE, what)
}
