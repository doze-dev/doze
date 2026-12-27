//! The question before a project whose folder was moved or renamed starts without the data it had
//! ([`doze_projects::moved`]): `doze up` asks whether to take it over, before anything starts. Whatever else would start the
//! stack refuses and names `doze up`; without a terminal, or with `--json`, so does `up`, and names both flags. A `-y` is no
//! answer: it is not a question of yes or no.
//!
//! Without a person there, what is only a guess ([`How::sure`]) stops nothing: a script that checks out into a new folder each
//! time would never start again. It is said then, by `up` each time, where the other data is.

use crate::cli::args::Up;
use crate::cmd::backup::listed;
use crate::cmd::down;
use crate::cmd::report::Report;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, More, OldFolder, ids};
use crate::output::{Done, Mode};
use crate::plan::{Op, Plan};
use crate::stack::{self, Stack};
use crate::view::View;
use doze_config::Config;
use doze_daemon::ctl::{RunDir, StackLock};
use doze_projects::legacy::{self, Opts};
use doze_projects::moved::{self, Here, How};
use doze_projects::{Project, StackKey};
use std::path::{Path, PathBuf};

/// What the flags say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Take,
    Empty,
    Nothing,
}

impl Said {
    fn of(a: &Up) -> Said {
        match (a.take_data, a.start_empty) {
            (true, _) => Said::Take,
            (_, true) => Said::Empty,
            _ => Said::Nothing,
        }
    }
}

/// Where doze.hcl is.
fn config_of(ctx: &Ctx<'_>, cfg: &Config) -> PathBuf {
    doze_config::paths::clean(&ctx.cwd.join(&cfg.path))
}

fn before(ctx: &Ctx<'_>, cfg: &Config) -> Option<(Project, How)> {
    let blocks = crate::cmd::declared::names(cfg);
    let config = config_of(ctx, cfg);
    let here = Here {
        dir: Path::new(&cfg.data_dir),
        config: &config,
        stack: &cfg.stack(),
        blocks: &blocks,
    };
    moved::before(Path::new(&cfg.home), here)
}

/// The data that nobody said yet what becomes of.
fn open(ctx: &Ctx<'_>, cfg: &Config) -> Option<(Project, How)> {
    let dir = Path::new(&cfg.data_dir);
    before(ctx, cfg).filter(|(p, how)| {
        *how != How::Copied && !moved::ran_here(dir) && !moved::left(dir, p.dir())
    })
}

/// Asks which data the stack starts with, and does it; `Some`: neither was chosen, and nothing changes. `runs`: a daemon
/// runs it here already.
pub(crate) fn ask(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    (stack, cfg): (&Stack, &Config),
    (a, runs): (&Up, bool),
) -> Result<Option<Done>, Diagnostic> {
    if a.dry.dry_run {
        return Ok(None);
    }
    let said = Said::of(a);
    // Only what is asked for by name goes over what the stack has here by now.
    let found = match said {
        Said::Take => before(ctx, cfg).filter(|(_, how)| *how != How::Copied),
        _ if runs => None,
        _ => open(ctx, cfg),
    };
    let Some((old, how)) = found else {
        return match said {
            Said::Take => Err(Diagnostic::new(
                ids::FLAGS_DISAGREE,
                "no data of this stack was found under an older name of its folder",
            )
            .fix("doze up")),
            _ => Ok(None),
        };
    };
    let take = match said {
        Said::Take if runs => {
            return Err(Diagnostic::new(
                ids::DAEMON_REFUSED,
                "the stack runs here: its data cannot be changed for the older one now",
            )
            .fix("doze down, then doze up --take-data"));
        }
        Said::Take => true,
        Said::Empty => false,
        Said::Nothing if !attended(ctx, mode) && !how.sure() => {
            note(ctx, cfg, |p| moved::note_found(p, old.dir()))?;
            return Ok(None);
        }
        Said::Nothing if !attended(ctx, mode) => {
            return Err(needs_an_answer(&old, how, "doze up --take-data"));
        }
        Said::Nothing => match choose(ctx, &old, how) {
            Some(take) => take,
            None => {
                let r = Report::new(mode);
                r.say(ctx.out, &mode.out().dim("nothing was changed"));
                return Ok(Some(Done::ok(View::Verbs(r))));
            }
        },
    };
    match take {
        true => take_over(ctx, stack, cfg, &old)?,
        false => note(ctx, cfg, |p| moved::note_left(p, old.dir()))?,
    }
    Ok(None)
}

/// A person is there to answer.
fn attended(ctx: &Ctx<'_>, mode: &Mode) -> bool {
    ctx.interactive() && !mode.json && !mode.yes
}

/// What is said of the old one.
fn said(old: &Project, how: How) -> String {
    let folder = doze_os::fs::shown_text(&folder_of(old));
    let blocks = listed(&moved::blocks_with_data(old.dir()));
    let gone = match doze_daemon::shares::folder_is_gone(&folder_of(old)) {
        true => "which is not there any more",
        false => "which cannot be reached now (is its disk connected?)",
    };
    match how {
        How::Perhaps => format!(
            "a stack called {} with the same blocks ran from {folder}, {gone}: it may be this one under its old name. What \
             it kept ({blocks}) is there still, and is not used here",
            old.name
        ),
        How::Named => format!(
            "a stack called {} ran from {folder}, {gone}: it may be this one. What it kept ({blocks}) is there still, and is \
             not used here",
            old.name
        ),
        _ => format!(
            "this project was in {folder} before. What it kept there ({blocks}) is there still, and is not used here"
        ),
    }
}

fn folder_of(old: &Project) -> String {
    let config = Path::new(&old.config);
    let folder = config.parent().unwrap_or(config);
    folder.to_string_lossy().into_owned()
}

/// Which it is; `None`: neither.
fn choose(ctx: &mut Ctx<'_>, old: &Project, how: How) -> Option<bool> {
    let state = doze_os::fs::shown(old.dir()).to_string();
    let _ = writeln!(ctx.err, "{} (in {state}).", said(old, how));
    if down::identify(&StackKey::new(old.dir())).is_some() {
        let _ = writeln!(ctx.err, "It runs there still, and is stopped first.");
    }
    let _ = writeln!(ctx.err, "  1  take that data over");
    let _ = writeln!(ctx.err, "  2  start empty; the old data stays where it is");
    let _ = write!(ctx.err, "Which? [1] ");
    let _ = ctx.err.flush();
    match ctx.host.read_line()?.trim() {
        "" | "1" => Some(true),
        "2" => Some(false),
        _ => None,
    }
}

fn needs_an_answer(old: &Project, how: How, fix: &str) -> Diagnostic {
    let mut d = Diagnostic::new(ids::NEEDS_YES, said(old, how))
        .note(format!("it is in {}", doze_os::fs::shown(old.dir())))
        .note("doze up --take-data takes it over; doze up --start-empty starts without it, and leaves it there")
        .note("nothing was started")
        .fix(fix);
    d.more = Some(Box::new(More {
        old_folder: Some(OldFolder {
            folder: folder_of(old),
            stack: old.name.clone(),
            state: old.dir().to_string_lossy().into_owned(),
            blocks: moved::blocks_with_data(old.dir()),
            sure: how.sure(),
        }),
        ..More::default()
    }));
    d
}

/// Moves the old state folder to where this project's is looked for, both held; what still runs from it is stopped as
/// `doze down` stops it.
fn take_over(
    ctx: &mut Ctx<'_>,
    stack: &Stack,
    cfg: &Config,
    old: &Project,
) -> Result<(), Diagnostic> {
    let from = StackKey::new(old.dir());
    let refused = |why: String| {
        Diagnostic::new(ids::DAEMON_REFUSED, why)
            .note("nothing was moved, and nothing was started")
            .fix("doze up --take-data, once that is clear")
    };
    let _here = stack::lock(ctx, stack)?;
    let _there = StackLock::take(&RunDir::of(from.dir()))
        .map_err(|e| refused(format!("the lock of {}: {e}", from.dir().display())))?;
    if let Some(pid) = down::identify(&from) {
        if !down::stop(&from, pid, &mut down::on(ctx))? {
            return Err(refused(format!("its daemon (pid {pid}) is another user's")));
        }
        down::clear(&down::leftovers(&from));
    } else {
        let mut say = down::on(ctx);
        doze_daemon::stop_leftovers(from.dir(), &mut say).map_err(refused)?;
    }
    let to = StackKey::new(&cfg.data_dir);
    let opts = Opts {
        legacy_ctl_held: true,
        new_ctl_held: true,
        ..Opts::default()
    };
    let (aside, _held) = legacy::take_over(&from, &to, opts).map_err(|e| refused(e.line()))?;
    // The record says where the project is now, whatever comes next.
    // Its containers are called after the stack's name of then: a new one is asked about from that.
    note(ctx, cfg, |p| p.name.clone_from(&old.name))?;
    let kept = aside.map_or_else(String::new, |a| {
        format!("; what was here is kept in {}", doze_os::fs::shown(&a))
    });
    let _ = writeln!(
        ctx.err,
        "took over what this project kept in {}{kept}",
        doze_os::fs::shown(from.dir())
    );
    Ok(())
}

/// Writes the project's record with where it is now, and `change`.
fn note(ctx: &Ctx<'_>, cfg: &Config, change: impl FnOnce(&mut Project)) -> Result<(), Diagnostic> {
    let config = config_of(ctx, cfg);
    doze_projects::update(Path::new(&cfg.data_dir), |p| {
        p.config = config.to_string_lossy().into_owned();
        p.name = cfg.stack();
        moved::note_folder(p, &config);
        change(p);
    })
    .map_err(|e| {
        let what = format!("could not write down which data the stack starts with: {e}");
        Diagnostic::new(ids::HOME_UNUSABLE, what)
    })
}

/// Refuses for any command but `doze up`. A guess that nobody is there for is said, once, unless `up` did.
pub(crate) fn refuse(ctx: &mut Ctx<'_>, mode: &Mode, cfg: &Config) -> Result<(), Diagnostic> {
    match open(ctx, cfg) {
        Some((old, how)) if !attended(ctx, mode) && !how.sure() => {
            if !moved::found(Path::new(&cfg.data_dir), old.dir()) {
                note(ctx, cfg, |p| moved::note_found(p, old.dir()))?;
                let _ = writeln!(ctx.err, "{}", beside(&old, how));
            }
            Ok(())
        }
        Some((old, how)) => Err(needs_an_answer(&old, how, "doze up, which asks")),
        None => Ok(()),
    }
}

/// What a start says of data that is under another folder's name: of the old one for as long as it is there, of the one that
/// this folder is a copy of at the first start.
pub(crate) fn notice(ctx: &Ctx<'_>, mode: &Mode, cfg: &Config) -> Option<String> {
    let dir = Path::new(&cfg.data_dir);
    let (old, how) = before(ctx, cfg)?;
    let ran = moved::ran_here(dir);
    let answered = moved::left(dir, old.dir());
    // Asked of, or refused, then.
    let asks = !ran && !answered && (how.sure() || attended(ctx, mode));
    let unasked = !ran || moved::found(dir, old.dir());
    match how {
        How::Copied => (!ran).then(|| {
            format!(
                "{} has a stack called {} too. This folder has data of its own, and its apps, services and modules start \
                 with none",
                doze_os::fs::shown_text(&folder_of(&old)),
                old.name
            )
        }),
        _ if asks => None,
        // A home of an older doze, where nobody was asked: too weak a guess to repeat for ever.
        How::Perhaps if !answered && !unasked => None,
        How::Moved | How::Named | How::Perhaps => Some(beside(&old, how)),
    }
}

/// Where the data is that the stack starts beside.
fn beside(old: &Project, how: How) -> String {
    format!(
        "{} (in {}). To have it back: doze down, then doze up --take-data, which keeps what is here now beside it",
        said(old, how),
        doze_os::fs::shown(old.dir())
    )
}

/// `--dry-run`: a step for the question.
pub(crate) fn steps(ctx: &Ctx<'_>, plan: &mut Plan, cfg: &Config) {
    let asks = |(_, how): &(Project, How)| how.sure() || ctx.interactive();
    if let Some((old, how)) = open(ctx, cfg).filter(asks) {
        let what = "ask which data to start with";
        let said = format!("{} (in {})", said(&old, how), doze_os::fs::shown(old.dir()));
        plan.step_first(&cfg.stack(), Op::Do, what, said);
    }
}
