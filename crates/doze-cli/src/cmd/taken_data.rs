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
use crate::cmd::stack_line::Change;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::stack::{self, Stack};
use doze_config::Config;
use doze_daemon::ctl::{RunDir, StackLock};
use doze_projects::half_way::{Kind, Of, Plan, RealDisk};
use doze_projects::moved::{self, Taken};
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
    fn change(&self) -> Option<&Change> {
        match self {
            Decided::Take(_, change) | Decided::GiveBack(_, change) => change.as_deref(),
            _ => None,
        }
    }

    /// `cfg` with the name that the stack has then: what is asked, or said, from here on is about that one.
    pub(crate) fn named(&self, mut cfg: Config) -> Config {
        if let Some(change) = self.change() {
            cfg.stack_name.clone_from(&change.name);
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
        let changes = self.change().is_some();
        self.done(ctx, stack, cfg)?;
        changes
            .then(|| stack.loader.shape(&stack.project))
            .transpose()
    }

    fn done(self, ctx: &mut Ctx<'_>, stack: &Stack, cfg: &Config) -> Result<(), Diagnostic> {
        match self {
            Decided::Nothing => Ok(()),
            Decided::Take(old, change) => take_over(ctx, stack, cfg, (&old, change.as_deref())),
            Decided::Leave(old) if old.is_empty() => Ok(()),
            Decided::Leave(old) => note(ctx, cfg, |p| {
                old.iter().for_each(|old| moved::note_left(p, old));
            }),
            Decided::GiveBack(taken, change) => {
                give_back(ctx, stack, cfg, (*taken, change.as_deref()))
            }
            Decided::GoOn(plan) => {
                let lock = stack::lock(ctx, stack)?;
                match left(here(cfg))? {
                    Some(now) if now == *plan => carry_out(ctx, cfg, &plan, lock),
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

/// Between the look that the answer is about and the stack's lock another command did it.
fn meanwhile() -> Diagnostic {
    let what =
        "another doze moved data of this stack meanwhile, so what was asked is not so any more";
    Diagnostic::new(ids::DAEMON_REFUSED, what)
        .note("nothing was moved, and nothing was started")
        .fix("doze up, which looks again")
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
            .fix(format!(
                "delete {}, which only says what was planned, then doze up",
                shown(&file)
            ));
    }
    Diagnostic::new(ids::DAEMON_REFUSED, what)
        .note(plan.places())
        .note("nothing is deleted, and nothing was started")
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
    (old, change): (&Project, Option<&Change>),
) -> Result<(), Diagnostic> {
    let from = StackKey::new(old.dir());
    let refused = refused(Kind::Take);
    let lock = stack::lock(ctx, stack)?;
    // Before anything: taken twice, what the first one took would be set aside, and the stack would start empty.
    whole(here(cfg))?;
    if moved::taken(here(cfg)).is_some() || !from.record().exists() {
        return Err(meanwhile());
    }
    let there = StackLock::take_there(&RunDir::of(from.dir()))
        .map_err(|e| refused(format!("the lock of {}: {e}", from.dir().display())))?;
    // Another project may have waited for the same data.
    let Some(there) = there.filter(|_| from.record().exists()) else {
        return Err(meanwhile());
    };
    if let Some(pid) = down::identify(&from) {
        if !down::stop(&from, pid, &mut down::on(ctx))? {
            return Err(refused(format!("its daemon (pid {pid}) is another user's")));
        }
        down::clear(&down::leftovers(&from));
    }
    later_notes(cfg, &old.name, from.dir()).map_err(&refused)?;
    let config = config_of(ctx, cfg);
    let plan = Plan::take(old, of(cfg, &config, &cfg.stack()));
    let plan = plan.having(change.map(|c| c.wrote.clone()));
    drop(there);
    with_the_file(ctx, cfg, (&plan, change), lock)
}

/// [`carry_out`], with doze.hcl changed before it: stopped between the two, the containers have the data that goes with the
/// name, and the question of the folders is asked again. Where nothing was moved after all, neither is the file changed.
fn with_the_file(
    ctx: &mut Ctx<'_>,
    cfg: &Config,
    (plan, change): (&Plan, Option<&Change>),
    lock: StackLock,
) -> Result<(), Diagnostic> {
    let Some(change) = change else {
        return carry_out(ctx, cfg, plan, lock);
    };
    change.write().map_err(refused(plan.kind))?;
    let done = carry_out(ctx, cfg, plan, lock);
    match done.is_err() && !plan.has_moved() {
        true => change.back(),
        false => {
            let _ = writeln!(ctx.err, "{}", change.said());
        }
    }
    done
}

/// What [`take_over`] moved, back where it was, and what it set aside here again.
fn give_back(
    ctx: &mut Ctx<'_>,
    stack: &Stack,
    cfg: &Config,
    (taken, change): (Taken, Option<&Change>),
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
    let plan = Plan::give_back(taken, of(cfg, &config, &cfg.stack()));
    with_the_file(ctx, cfg, (&plan, change), lock)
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
        .run(&RealDisk, &[here(cfg)], Held::given(lock))
        .map_err(|stopped| half(stopped.why))?;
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
            writeln!(
                ctx.err,
                "put the data back in {old}. The stack starts with {had}"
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

/// Where doze.hcl is.
pub(crate) fn config_of(ctx: &Ctx<'_>, cfg: &Config) -> PathBuf {
    doze_config::paths::clean(&ctx.cwd.join(&cfg.path))
}

/// Writes the project's record with where it is now, and `change`.
pub(crate) fn note(
    ctx: &Ctx<'_>,
    cfg: &Config,
    change: impl FnOnce(&mut Project),
) -> Result<(), Diagnostic> {
    let config = config_of(ctx, cfg);
    doze_projects::update(here(cfg), |p| {
        p.config = config.to_string_lossy().into_owned();
        p.name = cfg.stack();
        moved::note_folder(p, &config);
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
