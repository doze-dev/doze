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
use crate::cmd::taken_data::{self, Decided, config_of, note};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, More, OldFolder, ids};
use crate::output::{Done, Mode};
use crate::plan::{Op, Plan};
use crate::view::View;
use doze_config::{Config, Instance};
use doze_projects::moved::{self, Here, How};
use doze_projects::{Project, StackKey};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

/// What the flags say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Take,
    Empty,
    /// What was taken over goes back.
    Back,
    Nothing,
}

impl Said {
    fn of(a: &Up) -> Said {
        match (a.take_data, a.start_empty, a.give_data_back) {
            (true, _, _) => Said::Take,
            (_, true, _) => Said::Empty,
            (_, _, true) => Said::Back,
            _ => Said::Nothing,
        }
    }

    fn flag(self) -> &'static str {
        match self {
            Said::Take => "--take-data",
            Said::Empty => "--start-empty",
            Said::Back => "--give-data-back",
            Said::Nothing => "",
        }
    }
}

/// Whether a flag says what becomes of the data under another name: then none is moved before that.
pub(crate) fn answered(a: &Up) -> bool {
    matches!(Said::of(a), Said::Take | Said::Empty)
}

fn all_before(ctx: &Ctx<'_>, cfg: &Config) -> Vec<(Project, How)> {
    let blocks = crate::cmd::declared::names(cfg);
    let config = config_of(ctx, cfg);
    let here = Here {
        dir: Path::new(&cfg.data_dir),
        config: &config,
        stack: &cfg.stack(),
        blocks: &blocks,
    };
    moved::all_before(Path::new(&cfg.home), here)
}

fn before(ctx: &Ctx<'_>, cfg: &Config) -> Option<(Project, How)> {
    all_before(ctx, cfg).into_iter().next()
}

/// Those that no person said to start without.
fn unanswered(ctx: &Ctx<'_>, cfg: &Config) -> impl Iterator<Item = (Project, How)> {
    let dir = PathBuf::from(&cfg.data_dir);
    all_before(ctx, cfg)
        .into_iter()
        .filter(move |(p, how)| *how != How::Copied && !moved::left(&dir, p.dir()))
}

/// The data that nobody said yet what becomes of.
fn open(ctx: &Ctx<'_>, cfg: &Config) -> Option<(Project, How)> {
    match moved::ran_here(Path::new(&cfg.data_dir)) {
        true => None,
        false => unanswered(ctx, cfg).next(),
    }
}

/// Asks which data the stack starts with; `Break`: nothing was chosen, and nothing changes. `runs`: a daemon runs it here
/// already. What is chosen is done later ([`Decided::act`]).
pub(crate) fn ask(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    cfg: &Config,
    (a, runs): (&Up, bool),
) -> Result<ControlFlow<Done, Decided>, Diagnostic> {
    let dir = Path::new(&cfg.data_dir);
    let half = taken_data::left(dir)?.filter(|_| !runs);
    let goes_on = half.filter(|p| p.kind.flag() == Said::of(a).flag());
    if goes_on.is_none() && !runs {
        taken_data::whole(dir)?;
    }
    if a.dry.dry_run {
        return Ok(ControlFlow::Continue(Decided::Nothing));
    }
    if let Some(plan) = goes_on {
        return Ok(ControlFlow::Continue(Decided::GoOn(Box::new(plan))));
    }
    let decided = match Said::of(a) {
        Said::Take | Said::Back if runs => {
            return Err(Diagnostic::new(
                ids::DAEMON_REFUSED,
                "the stack runs here: its data cannot be changed for other data now",
            )
            .fix(format!("doze down, then doze up {}", Said::of(a).flag())));
        }
        Said::Take => to_take(ctx, cfg)?,
        Said::Back => to_give_back(cfg)?,
        _ if runs => Decided::Nothing,
        // Of all there is, whether the stack ran here or not: nothing asks, or refuses, after it.
        Said::Empty => Decided::Leave(
            unanswered(ctx, cfg)
                .map(|(old, _)| old.dir().to_path_buf())
                .collect(),
        ),
        Said::Nothing => match open(ctx, cfg) {
            None => Decided::Nothing,
            Some((old, how)) if !attended(ctx, mode) && !how.stops() => {
                note(ctx, cfg, |p| moved::note_found(p, old.dir()))?;
                Decided::Nothing
            }
            Some((old, how)) if !attended(ctx, mode) => {
                // What a script does without reading takes nothing that may be another's.
                let fix = match how.sure() {
                    true => "doze up --take-data",
                    false => "doze up --start-empty",
                };
                return Err(needs_an_answer(cfg, &old, how, fix));
            }
            Some((old, how)) => match choose(ctx, cfg, old, how) {
                Some(decided) => decided,
                None => {
                    let r = Report::new(mode);
                    r.say(ctx.out, &mode.out().dim("nothing was changed"));
                    return Ok(ControlFlow::Break(Done::ok(View::Verbs(r))));
                }
            },
        },
    };
    Ok(ControlFlow::Continue(decided))
}

/// Asked for by name it goes over what the stack has here by now.
fn to_take(ctx: &Ctx<'_>, cfg: &Config) -> Result<Decided, Diagnostic> {
    let taken = moved::taken(Path::new(&cfg.data_dir));
    match (before(ctx, cfg).filter(|(_, how)| *how != How::Copied), taken) {
        (Some((old, _)), None) => Ok(Decided::Take(Box::new(old))),
        // What was here before that is kept for one way back only.
        (Some((old, _)), Some(first)) => Err(Diagnostic::new(
            ids::FLAGS_DISAGREE,
            format!(
                "there is data in {}, and this project took over other data already, from {}: that is given back first",
                doze_os::fs::shown(old.dir()),
                doze_os::fs::shown(&first.state)
            ),
        )
        .note("nothing was moved, and nothing was started")
        .fix("doze up --give-data-back, then doze down and doze up --take-data")),
        // Said again, after a question that came later: it was done.
        (None, Some(first)) if !first.state.exists() => Ok(Decided::Nothing),
        _ => Err(Diagnostic::new(
            ids::FLAGS_DISAGREE,
            "no data of this stack was found under an older name of its folder",
        )
        .fix("doze up")),
    }
}

fn to_give_back(cfg: &Config) -> Result<Decided, Diagnostic> {
    let no = |why: String| Err(Diagnostic::new(ids::FLAGS_DISAGREE, why).fix("doze up"));
    match moved::taken(Path::new(&cfg.data_dir)) {
        None => no("this project took over no data from another folder".into()),
        Some(t) if t.state.exists() => no(format!(
            "the data was in {}, and there is something there again: move that away first",
            doze_os::fs::shown(&t.state)
        )),
        Some(t) => Ok(Decided::GiveBack(Box::new(t))),
    }
}

/// A person is there to answer.
fn attended(ctx: &Ctx<'_>, mode: &Mode) -> bool {
    ctx.interactive() && !mode.json && !mode.yes
}

/// What is said of the old one.
fn said(cfg: &Config, old: &Project, how: How) -> String {
    let folder = doze_os::fs::shown_text(&folder_of(old));
    let blocks = listed(&moved::at_stake(old, &cfg.stack(), how));
    let gone = match doze_projects::away::gone(&folder_of(old)) {
        true => "which is not there any more",
        false => "which cannot be reached now (is its disk connected?)",
    };
    match how {
        How::Perhaps => format!(
            "a stack called {} with the same blocks ran from {folder}, {gone}: it may be this one under its old name. What \
             it kept ({blocks}) is there still, and is not used here",
            old.name
        ),
        How::Led => {
            let then = match moved::led_to(old) {
                Some(name) => format!("led to another folder then, one called {name}"),
                None => "may have led to another folder then".to_owned(),
            };
            format!(
                "a stack called {} ran from {folder}, and that path {then}: it may be another project's. What it kept ({blocks}) \
                 is there still, and is not used here",
                old.name
            )
        }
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

const THEY_STAY: &str = "whichever it is, the stack's containers go on with the data they have: that is not kept there, but in the containers engine under the stack's name";

/// The stack has containers of its own, called as they were.
fn containers_stay(cfg: &Config, old: &Project) -> bool {
    let own = |i: &Instance| i.enabled && i.container().is_some() && i.shared().is_none();
    old.name == cfg.stack() && cfg.instances.iter().any(own)
}

fn folder_of(old: &Project) -> String {
    let config = Path::new(&old.config);
    let folder = config.parent().unwrap_or(config);
    folder.to_string_lossy().into_owned()
}

/// Which it is; `None`: neither. The one key that is pressed without reading takes no data that may be another project's, and
/// of a project whose disk is away it is not offered at all: that is as likely there still.
fn choose(ctx: &mut Ctx<'_>, cfg: &Config, old: Project, how: How) -> Option<Decided> {
    let state = doze_os::fs::shown(old.dir()).to_string();
    let _ = writeln!(ctx.err, "{} (in {state}).", said(cfg, &old, how));
    if containers_stay(cfg, &old) {
        let _ = writeln!(ctx.err, "{THEY_STAY}.");
    }
    if !how.sure() && !doze_projects::away::gone(&folder_of(&old)) {
        let _ = writeln!(
            ctx.err,
            "If it is: doze up --take-data takes that data over."
        );
        let _ = write!(ctx.err, "Start without it? [y/N] ");
        let _ = ctx.err.flush();
        let yes = matches!(ctx.host.read_line()?.trim(), "y" | "Y" | "yes");
        return yes.then(|| Decided::Leave(vec![old.dir().to_path_buf()]));
    }
    if down::identify(&StackKey::new(old.dir())).is_some() {
        let _ = writeln!(ctx.err, "It runs there still, and is stopped first.");
    }
    let _ = writeln!(ctx.err, "  1  take that data over");
    let _ = writeln!(ctx.err, "  2  start empty; the old data stays where it is");
    let _ = match how.sure() {
        true => write!(ctx.err, "Which? [1] "),
        false => write!(ctx.err, "Which? (Enter: neither, and nothing starts) "),
    };
    let _ = ctx.err.flush();
    match ctx.host.read_line()?.trim() {
        "" if how.sure() => Some(Decided::Take(Box::new(old))),
        "1" => Some(Decided::Take(Box::new(old))),
        "2" => Some(Decided::Leave(vec![old.dir().to_path_buf()])),
        _ => None,
    }
}

fn needs_an_answer(cfg: &Config, old: &Project, how: How, fix: &str) -> Diagnostic {
    let stay = containers_stay(cfg, old);
    let mut d = Diagnostic::new(ids::NEEDS_YES, said(cfg, old, how))
        .note(format!("it is in {}", doze_os::fs::shown(old.dir())))
        .note("doze up --take-data takes it over; doze up --start-empty starts without it, and leaves it there")
        .note("nothing was started")
        .fix(fix);
    d.notes.extend(stay.then(|| THEY_STAY.to_owned()));
    d.more = Some(Box::new(More {
        old_folder: Some(OldFolder {
            folder: folder_of(old),
            stack: old.name.clone(),
            state: old.dir().to_string_lossy().into_owned(),
            blocks: moved::at_stake(old, &cfg.stack(), how),
            sure: how.sure(),
            led_to: (how == How::Led).then(|| moved::led_to(old)).flatten(),
            containers_stay: stay,
        }),
        ..More::default()
    }));
    d
}

/// Refuses for any command but `doze up`. A guess that nobody is there for is said, once, unless `up` did.
pub(crate) fn refuse(ctx: &mut Ctx<'_>, mode: &Mode, cfg: &Config) -> Result<(), Diagnostic> {
    match open(ctx, cfg) {
        Some((old, how)) if !attended(ctx, mode) && !how.stops() => {
            if !moved::found(Path::new(&cfg.data_dir), old.dir()) {
                note(ctx, cfg, |p| moved::note_found(p, old.dir()))?;
                let _ = writeln!(ctx.err, "{}", beside(cfg, &old, how));
            }
            Ok(())
        }
        Some((old, how)) => Err(needs_an_answer(cfg, &old, how, "doze up, which asks")),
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
    let asks = !ran && !answered && (how.stops() || attended(ctx, mode));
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
        // Only doze's notes of containers: those go on, and there is nothing to have back.
        How::Moved | How::Led if moved::kept(&old, &cfg.stack()).is_empty() => None,
        How::Moved | How::Led | How::Named | How::Perhaps => Some(beside(cfg, &old, how)),
    }
}

/// Where the data is that the stack starts beside.
fn beside(cfg: &Config, old: &Project, how: How) -> String {
    format!(
        "{} (in {}). To have it back: doze down, then doze up --take-data, which keeps what is here now beside it",
        said(cfg, old, how),
        doze_os::fs::shown(old.dir())
    )
}

/// `--dry-run`: a step for the question.
pub(crate) fn steps(ctx: &Ctx<'_>, plan: &mut Plan, cfg: &Config) {
    let asks = |(_, how): &(Project, How)| how.stops() || ctx.interactive();
    if let Some((old, how)) = open(ctx, cfg).filter(asks) {
        let what = "ask which data to start with";
        let said = format!(
            "{} (in {})",
            said(cfg, &old, how),
            doze_os::fs::shown(old.dir())
        );
        plan.step_first(&cfg.stack(), Op::Do, what, said);
    }
}
