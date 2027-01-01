//! The question before a project whose folder was moved or renamed starts without the data it had
//! ([`doze_projects::moved`]): `doze up` asks whether to take it over, before anything starts. Whatever else would start the
//! stack refuses and names `doze up`; without a terminal, or with `--json`, so does `up`, and names both flags. A `-y` is no
//! answer: it is not a question of yes or no.
//!
//! The state folder is not all of a project's data: its containers keep theirs in the containers engine, under the stack's
//! name, and that went with the folder's where doze.hcl does not say it. So "take it over" is one answer for both: the name
//! they know is written in doze.hcl as the stack's, which the question says ([`writes`]):
//!
//! | the name now is | its containers kept data | taken over | started empty |
//! |---|---|---|---|
//! | the one it had | whichever | doze.hcl stays as it is, they go on | the same: they go on, which is said |
//! | another | no | doze.hcl stays as it is | the same |
//! | another | yes | doze.hcl gets the name it had, they go on | they start empty, and the old ones stay |
//!
//! Without a person there, what is only a guess ([`How::sure`]) stops nothing: a script that checks out into a new folder each
//! time would never start again. It is said then, by `up` each time, where the other data is.

use crate::cli::args::Up;
use crate::cmd::backup::listed;
use crate::cmd::down;
use crate::cmd::report::Report;
use crate::cmd::stack_line::{self, Change};
use crate::cmd::taken_data::{self, Decided, config_of, note};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, More, OldFolder, ids};
use crate::output::{Done, Mode};
use crate::plan::{Op, Plan};
use crate::view::View;
use doze_config::{Config, Instance};
use doze_daemon::ctl::RunDir;
use doze_daemon::places;
use doze_projects::moved::{self, Here, How};
use doze_projects::{Project, StackKey, legacy};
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
        match (a.take_data.is_some(), a.start_empty, a.give_data_back) {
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

/// The command that does what a dry run of `a` shows.
pub(crate) fn command(a: &Up) -> String {
    let named = a.take_data.as_deref().filter(|name| !name.is_empty());
    match (Said::of(a).flag(), named) {
        ("", _) => "doze up".to_owned(),
        (flag, Some(name)) => format!("doze up {flag}={name}"),
        (flag, None) => format!("doze up {flag}"),
    }
}

/// Whether a flag says what becomes of the data under another name: then none is moved before that.
pub(crate) fn answered(a: &Up) -> bool {
    matches!(Said::of(a), Said::Take | Said::Empty)
}

/// One that was found, and what it is to the project.
type Old = (Project, How);

fn all_before(ctx: &Ctx<'_>, cfg: &Config) -> Vec<Old> {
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

/// Those whose data can be taken over, answered or not: all but the original of a copy.
fn to_have(ctx: &Ctx<'_>, cfg: &Config) -> Vec<Old> {
    let mut all = all_before(ctx, cfg);
    all.retain(|(_, how)| *how != How::Copied);
    all
}

/// Those that no person said to start without.
fn unanswered(ctx: &Ctx<'_>, cfg: &Config) -> Vec<Old> {
    let mut all = to_have(ctx, cfg);
    all.retain(|(old, _)| !moved::left(Path::new(&cfg.data_dir), old.dir()));
    all
}

/// The data that nobody said yet what becomes of.
fn open(ctx: &Ctx<'_>, cfg: &Config) -> Vec<Old> {
    match moved::ran_here(Path::new(&cfg.data_dir)) {
        true => Vec::new(),
        false => unanswered(ctx, cfg),
    }
}

/// The stack is not started unasked beside one of them.
fn stops(all: &[Old]) -> bool {
    all.iter().any(|(_, how)| how.stops())
}

/// It holds files, and not only doze's notes of containers.
fn has_files(cfg: &Config, old: &Project) -> bool {
    !moved::kept(old, &cfg.stack()).is_empty()
}

/// More than one of them holds files: then none is picked, and each has a command of its own.
fn several(cfg: &Config, all: &[Old]) -> bool {
    all.iter().filter(|(old, _)| has_files(cfg, old)).count() > 1
}

/// The command that takes over `old`; `one`: there is no other.
fn take(old: &Project, one: bool) -> String {
    match one {
        true => "doze up --take-data".to_owned(),
        false => format!("doze up --take-data={}", StackKey::new(old.dir()).slug()),
    }
}

/// The command of each that holds files. What it does besides is said with each ([`at`]).
fn takes(cfg: &Config, all: &[Old]) -> String {
    let with = all.iter().filter(|(old, _)| has_files(cfg, old));
    let all: Vec<String> = with.map(|(old, _)| take(old, false)).collect();
    all.join(", or ")
}

fn dirs(all: &[Old]) -> Vec<PathBuf> {
    all.iter().map(|(old, _)| old.dir().to_path_buf()).collect()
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
    taken_data::nobody_moves(ctx, dir)?;
    let half = taken_data::left(dir)?.filter(|_| !runs);
    let goes_on = half.filter(|p| p.kind.flag() == Said::of(a).flag());
    if goes_on.is_none() && !runs {
        taken_data::whole(dir)?;
    }
    // One that says nothing is asked then: that is a step of the plan ([`steps`]).
    if a.dry.dry_run && goes_on.is_none() && !matches!(Said::of(a), Said::Take | Said::Back) {
        return Ok(ControlFlow::Continue(Decided::Nothing));
    }
    if let Some(plan) = goes_on {
        let decided = Decided::GoOn(Box::new(plan));
        let then = decided.named(cfg.clone());
        if let Decided::GoOn(plan) = &decided {
            taken_data::still_free(ctx, &then, plan)?;
        }
        return Ok(ControlFlow::Continue(decided));
    }
    let decided = match Said::of(a) {
        Said::Take | Said::Back if runs => {
            let again = match a.take_data.as_deref() {
                Some(name) if !name.is_empty() => format!("--take-data={name}"),
                _ => Said::of(a).flag().to_owned(),
            };
            return Err(Diagnostic::new(
                ids::DAEMON_REFUSED,
                "the stack runs here: its data cannot be changed for other data now",
            )
            .fix(format!("doze down, then doze up {again}")));
        }
        Said::Take => {
            // A shell that completes a folder's name ends it with a slash.
            let named = a.take_data.as_deref().unwrap_or_default();
            to_take(ctx, cfg, named.trim_end_matches(std::path::is_separator))?
        }
        Said::Back => to_give_back(ctx, cfg)?,
        _ if runs => Decided::Nothing,
        // Of all there is, whether the stack ran here or not: nothing asks, or refuses, after it.
        Said::Empty => Decided::Leave(dirs(&unanswered(ctx, cfg))),
        Said::Nothing => match open(ctx, cfg) {
            all if all.is_empty() => Decided::Nothing,
            all if !attended(ctx, mode) && !stops(&all) => {
                note_found(ctx, cfg, &all)?;
                Decided::Nothing
            }
            // What a script does without reading takes nothing that may be another's.
            all if !attended(ctx, mode) => {
                let sure = !several(cfg, &all) && all.first().is_some_and(|(_, how)| how.sure());
                let fix = match sure {
                    true => "doze up --take-data",
                    false => "doze up --start-empty",
                };
                return Err(needs_an_answer(cfg, &all, fix));
            }
            all => match choose(ctx, cfg, all)? {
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

fn note_found(ctx: &Ctx<'_>, cfg: &Config, all: &[Old]) -> Result<(), Diagnostic> {
    note(ctx, cfg, |p| {
        dirs(all).iter().for_each(|dir| moved::note_found(p, dir));
    })
}

/// Asked for it goes over what the stack has here by now. `name`: the state folder it is in, empty for the only one.
fn to_take(ctx: &Ctx<'_>, cfg: &Config, name: &str) -> Result<Decided, Diagnostic> {
    let taken = moved::taken(Path::new(&cfg.data_dir));
    let no = |why: String| Diagnostic::new(ids::FLAGS_DISAGREE, why);
    let is = |dir: &Path| name.is_empty() || StackKey::new(dir).slug() == name;
    let all = to_have(ctx, cfg);
    // Said again, after a question that came later: it was done. Notes alone are nothing to have besides.
    let done = taken
        .as_ref()
        .is_some_and(|first| legacy::is_free(&first.state) && is(&first.state));
    if done && (!name.is_empty() || all.iter().all(|(old, _)| !has_files(cfg, old))) {
        return Ok(Decided::Nothing);
    }
    if several(cfg, &all) && !all.iter().any(|(old, _)| !name.is_empty() && is(old.dir())) {
        return Err(no(format!(
            "more than one state folder may be this project's: {}",
            each(cfg, &all)
        ))
        .note("nothing was moved, and nothing was started")
        .fix(takes(cfg, &all)));
    }
    match (all.into_iter().find(|(old, _)| is(old.dir())), taken) {
        (Some((old, _)), None) => taking(ctx, cfg, old),
        // What was here before that is kept for one way back only.
        (Some((old, _)), Some(first)) => Err(no(format!(
            "there is data in {}, and this project took over other data already, from {}: that is given back first",
            doze_os::fs::shown(old.dir()),
            doze_os::fs::shown(&first.state)
        ))
        .note("nothing was moved, and nothing was started")
        .fix(format!(
            "doze up --give-data-back, then doze down and {}",
            take(&old, false)
        ))),
        _ => Err(no(
            "no data of this stack was found under an older name of its folder".to_owned(),
        )
        .fix("doze up")),
    }
}

/// The name that the stack's containers kept their data under, where doze.hcl has another now: taking `old` over writes it
/// there.
fn writes(cfg: &Config, old: &Project) -> Result<Option<String>, Diagnostic> {
    let mut with = cfg.clone();
    with.data_dir = old.dir().to_string_lossy().into_owned();
    places::kept_under(&RunDir::of(old.dir()), &with, &old.name)
        .map_err(|why| Diagnostic::new(ids::HOME_UNUSABLE, why).note("nothing was started"))
}

/// All of the data of `old`: what is in its state folder, and what its containers have under the name it had.
fn taking(ctx: &Ctx<'_>, cfg: &Config, old: Project) -> Result<Decided, Diagnostic> {
    let name = writes(cfg, &old)?;
    let mut then = cfg.clone();
    if let Some(name) = &name {
        name.clone_into(&mut then.stack_name);
    }
    taken_data::free(ctx, &then, (&old, name.is_some()))?;
    let change = name.map(|name| Change::naming(ctx, cfg, &name).map(Box::new));
    Ok(Decided::Take(Box::new(old), change.transpose()?))
}

/// What taking it over does to doze.hcl, after "takes it over"; empty: nothing.
fn and_writes(name: Option<&str>) -> String {
    name.map_or_else(String::new, |name| {
        format!(
            ", and writes `{}` in doze.hcl, the name that its containers keep their data under",
            stack_line::line(name)
        )
    })
}

/// Each that holds files, with where it is.
fn each(cfg: &Config, all: &[Old]) -> String {
    let with = all.iter().filter(|(old, _)| has_files(cfg, old));
    let all: Vec<String> = with.map(|(old, how)| one_of(cfg, old, *how)).collect();
    all.join("; ")
}

/// [`at`], with what taking that one over writes.
fn one_of(cfg: &Config, old: &Project, how: How) -> String {
    let at = at(cfg, old, how);
    match writes(cfg, old).ok().flatten() {
        Some(name) => format!(
            "{at}. Taking it over{}",
            and_writes(Some(&name)).trim_start_matches(", and")
        ),
        None => at,
    }
}

/// What is said of the old one, with where its data is.
fn at(cfg: &Config, old: &Project, how: How) -> String {
    let state = doze_os::fs::shown(old.dir());
    format!("{} (in {state})", said(cfg, old, how))
}

fn to_give_back(ctx: &Ctx<'_>, cfg: &Config) -> Result<Decided, Diagnostic> {
    let no = |why: String| Err(Diagnostic::new(ids::FLAGS_DISAGREE, why).fix("doze up"));
    match moved::taken(Path::new(&cfg.data_dir)) {
        None => no("this project took over no data from another folder".into()),
        Some(t) if !legacy::is_free(&t.state) => no(format!(
            "the data was in {}, and there is something there again: move that away first",
            doze_os::fs::shown(&t.state)
        )),
        Some(t) => {
            let change = match &t.wrote {
                Some(wrote) => Change::undoing(ctx, cfg, wrote)?.map(Box::new),
                None => None,
            };
            Ok(Decided::GiveBack(Box::new(t), change))
        }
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
        How::Used => format!(
            "this project was in {folder} before, and another folder is there now, which started with what this one kept \
             ({blocks}) and uses it: this one is without it"
        ),
        How::Named => format!(
            "a stack called {} ran from {folder}, {}: it may be this one. What it kept ({blocks}) is there still, and is \
             not used here",
            old.name,
            leads_to(old).unwrap_or_else(|| gone.to_owned())
        ),
        _ => format!(
            "this project was in {folder} before. What it kept there ({blocks}) is there still, and is not used here"
        ),
    }
}

/// Where the path that it ran from leads now, when something is there.
fn leads_to(old: &Project) -> Option<String> {
    let folder = folder_of(old);
    let now = std::fs::canonicalize(&folder).ok()?;
    let now = doze_os::fs::shown(&now).to_string();
    Some(match now == folder {
        true => "where another folder is now".to_owned(),
        false => format!("which leads to {now} now"),
    })
}

const THEY_STAY: &str = "whichever it is, the stack's containers go on with the data they have: that is not kept there, but in the containers engine under the stack's name";

/// The stack has containers of its own, called as they were.
fn containers_stay(cfg: &Config, old: &Project) -> bool {
    old.name == cfg.stack() && has_containers(cfg)
}

/// Whether the stack has containers of its own, whose data is kept under its name.
pub(crate) fn has_containers(cfg: &Config) -> bool {
    let own = |i: &Instance| i.enabled && i.container().is_some() && i.shared().is_none();
    cfg.instances.iter().any(own)
}

fn folder_of(old: &Project) -> String {
    let config = Path::new(&old.config);
    let folder = config.parent().unwrap_or(config);
    folder.to_string_lossy().into_owned()
}

/// Which it is; `None`: neither. The one key that is pressed without reading changes nothing, and the data of a project whose
/// disk is away is not offered at all: that is as likely there still.
fn choose(ctx: &mut Ctx<'_>, cfg: &Config, all: Vec<Old>) -> Result<Option<Decided>, Diagnostic> {
    let one = !several(cfg, &all);
    let left = dirs(&all);
    if !one {
        for (old, how) in all.iter().filter(|(old, _)| has_files(cfg, old)) {
            let _ = writeln!(ctx.err, "{}.", one_of(cfg, old, *how));
        }
        let _ = writeln!(ctx.err, "To take one over: {}.", takes(cfg, &all));
        return Ok(without(ctx, left));
    }
    let Some((old, how)) = all.into_iter().next() else {
        return Ok(None);
    };
    let name = writes(cfg, &old)?;
    let _ = writeln!(ctx.err, "{}.", at(cfg, &old, how));
    if containers_stay(cfg, &old) {
        let _ = writeln!(ctx.err, "{THEY_STAY}.");
    }
    if !how.sure() && !doze_projects::away::gone(&folder_of(&old)) {
        let _ = writeln!(
            ctx.err,
            "If it is: doze up --take-data takes that data over{}.",
            and_writes(name.as_deref())
        );
        return Ok(without(ctx, left));
    }
    if down::identify(&StackKey::new(old.dir())).is_some() {
        let _ = writeln!(ctx.err, "It runs there still, and is stopped first.");
    }
    let _ = match &name {
        Some(name) => writeln!(
            ctx.err,
            "  1  go on with that data: the stack is called {name} again, the name that its containers keep their data under \
             (this writes {} in doze.hcl)",
            stack_line::line(name)
        ),
        None => writeln!(ctx.err, "  1  go on with that data"),
    };
    let _ = writeln!(
        ctx.err,
        "  2  start without it; the old data stays where it is"
    );
    let _ = write!(ctx.err, "Which? (Enter: neither, and nothing starts) ");
    let _ = ctx.err.flush();
    let answer = ctx.host.read_line().unwrap_or_default();
    match answer.trim() {
        "1" => taking(ctx, cfg, old).map(Some),
        "2" => Ok(Some(Decided::Leave(left))),
        _ => Ok(None),
    }
}

/// The question that takes nothing.
fn without(ctx: &mut Ctx<'_>, left: Vec<PathBuf>) -> Option<Decided> {
    let _ = write!(ctx.err, "Start without it? [y/N] ");
    let _ = ctx.err.flush();
    let yes = matches!(ctx.host.read_line()?.trim(), "y" | "Y" | "yes");
    yes.then_some(Decided::Leave(left))
}

fn needs_an_answer(cfg: &Config, all: &[Old], fix: &str) -> Diagnostic {
    let Some(((old, how), rest)) = all.split_first() else {
        return Diagnostic::new(ids::NEEDS_YES, "there is data under another name").fix(fix);
    };
    let stay = containers_stay(cfg, old);
    let name = match writes(cfg, old) {
        Ok(name) => name,
        Err(d) => return d,
    };
    let others: Vec<String> = rest
        .iter()
        .filter(|(old, _)| has_files(cfg, old))
        .map(|(old, how)| one_of(cfg, old, *how))
        .collect();
    let answers = match several(cfg, all) {
        true => format!(
            "to take one over: {} (the first one{}); doze up --start-empty starts without any, and leaves them there",
            takes(cfg, all),
            and_writes(name.as_deref()).trim_start_matches(", and")
        )
        .replace(" (the first one)", ""),
        false => format!(
            "doze up --take-data takes it over{}; doze up --start-empty starts without it, and leaves it there",
            and_writes(name.as_deref())
        ),
    };
    let mut d = Diagnostic::new(ids::NEEDS_YES, said(cfg, old, *how))
        .note(format!("it is in {}", doze_os::fs::shown(old.dir())));
    d.notes.extend(others.iter().cloned());
    let mut d = d.note(answers).note("nothing was started").fix(fix);
    d.notes.extend(stay.then(|| THEY_STAY.to_owned()));
    d.more = Some(Box::new(More {
        old_folder: Some(OldFolder {
            folder: folder_of(old),
            stack: old.name.clone(),
            state: old.dir().to_string_lossy().into_owned(),
            blocks: moved::at_stake(old, &cfg.stack(), *how),
            sure: how.sure(),
            used: *how == How::Used,
            led_to: (*how == How::Led).then(|| moved::led_to(old)).flatten(),
            others,
            containers_stay: stay,
            writes_stack: name,
        }),
        ..More::default()
    }));
    d
}

/// Refuses for any command but `doze up`. A guess that nobody is there for is said, once, unless `up` did.
pub(crate) fn refuse(ctx: &mut Ctx<'_>, mode: &Mode, cfg: &Config) -> Result<(), Diagnostic> {
    let all = open(ctx, cfg);
    if all.is_empty() {
        return Ok(());
    }
    if attended(ctx, mode) || stops(&all) {
        return Err(needs_an_answer(cfg, &all, "doze up, which asks"));
    }
    let dir = PathBuf::from(&cfg.data_dir);
    let one = !several(cfg, &all);
    let new = |(old, _): &&Old| !moved::found(&dir, old.dir());
    let lines: Vec<String> = all
        .iter()
        .filter(new)
        .map(|(old, how)| beside(cfg, old, *how, one))
        .collect();
    if !lines.is_empty() {
        note_found(ctx, cfg, &all)?;
    }
    for line in lines {
        let _ = writeln!(ctx.err, "{line}");
    }
    Ok(())
}

/// What a start says of data that is under another folder's name: of each old one for as long as it is there, and of the one
/// that this folder is a copy of at the first start. `decided`: what this start does about them.
pub(crate) fn notice(ctx: &Ctx<'_>, mode: &Mode, cfg: &Config, decided: &Decided) -> Vec<String> {
    let dir = Path::new(&cfg.data_dir);
    let ran = moved::ran_here(dir);
    let all = to_have(ctx, cfg);
    if all.is_empty() {
        let copy = all_before(ctx, cfg).into_iter().next();
        return copy.filter(|_| !ran).iter().map(copied).collect();
    }
    let open = open(ctx, cfg);
    // Asked of, or refused, then.
    let asks = matches!(decided, Decided::Nothing)
        && !open.is_empty()
        && (stops(&open) || attended(ctx, mode));
    if asks {
        return Vec::new();
    }
    let one = !several(cfg, &all);
    let line = |(old, how): &Old| match decided {
        Decided::Take(taken, _) if taken.dir() == old.dir() => None,
        Decided::GoOn(plan) if plan.names(old.dir()) => None,
        // Each that is left is said, where that is said.
        Decided::Leave(now) if now.iter().any(|dir| dir == old.dir()) => {
            Some(beside(cfg, old, *how, one))
        }
        // The other one goes on with it, and a person here said to leave it.
        _ if *how == How::Used && moved::left(dir, old.dir()) => None,
        // Only doze's notes of containers: those go on, and there is nothing to have back.
        _ if !has_files(cfg, old) => None,
        // A home of an older doze, where nobody was asked: too weak a guess to repeat for ever.
        _ if *how == How::Perhaps
            && ran
            && !moved::left(dir, old.dir())
            && !moved::found(dir, old.dir()) =>
        {
            None
        }
        _ => Some(beside(cfg, old, *how, one)),
    };
    all.iter().filter_map(line).collect()
}

fn copied((old, _): &Old) -> String {
    format!(
        "{} has a stack called {} too. This folder has data of its own, and its apps, services and modules start with none",
        doze_os::fs::shown_text(&folder_of(old)),
        old.name
    )
}

/// Where the data is that the stack starts beside; `one`: there is no other with files.
fn beside(cfg: &Config, old: &Project, how: How, one: bool) -> String {
    let at = at(cfg, old, how);
    match has_files(cfg, old) {
        true => format!(
            "{at}. To have it back: doze down, then {}, which keeps what is here now beside it{}",
            take(old, one),
            and_writes(writes(cfg, old).ok().flatten().as_deref())
        ),
        false => format!("{at}. It is doze's notes of containers alone"),
    }
}

/// `--dry-run`: the steps of what was `decided`, or one for the question.
pub(crate) fn steps(ctx: &Ctx<'_>, plan: &mut Plan, cfg: &Config, decided: &Decided) {
    if !matches!(decided, Decided::Nothing) {
        return decided.steps(ctx, plan, &cfg.stack());
    }
    let all = open(ctx, cfg);
    if !stops(&all) && !ctx.interactive() {
        return;
    }
    let one = !several(cfg, &all);
    // The first is named, whatever it holds.
    let named = all.iter().take(if one { 1 } else { all.len() });
    for (old, how) in named.filter(|(old, _)| one || has_files(cfg, old)).rev() {
        let what = "ask which data to start with";
        plan.step_first(&cfg.stack(), Op::Do, what, at(cfg, old, *how));
    }
}
