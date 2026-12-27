//! The question before a stack's data is left behind in another place: `shared` turned on or off for a container,
//! another name for a shared one, for the stack or for a block ([`doze_daemon::places`]). `doze up` asks it before it
//! stops anything, as it does before another major version of a database starts on data that is there. Every other command
//! that would start the stack's daemon on such a doze.hcl refuses, and names `doze up`.
//!
//! `--data-agreed` is the yes from a script, and so is a `-y` that a person types. `-y` with `--json` is not: a program
//! passes both to every command, and shows the question itself, handing over what it showed (`--data-agreed-as`).

use crate::cmd::report::Report;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, More, ids};
use crate::output::{Done, Mode};
use crate::plan::{Op, Plan};
use crate::stack::Stack;
use crate::view::View;
use doze_config::Config;
use doze_daemon::ctl::RunDir;
use doze_daemon::places::{self, Move};

const KEPT: &str = "doze deletes nothing here: the data left behind stays until you reset it";

/// What the flags say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Yes {
    Whatever,
    /// Only what these sentences say.
    To(Vec<String>),
}

impl Yes {
    fn covers(&self, moves: &[Move]) -> bool {
        match self {
            Yes::Whatever => true,
            Yes::To(shown) => moves.iter().all(|m| shown.contains(&m.said())),
        }
    }
}

/// `--data-agreed`, or `--data-agreed-as` with what the app showed.
pub(crate) fn given(leave: bool, shown: Option<&str>) -> Result<Option<Yes>, Diagnostic> {
    let Some(shown) = shown else {
        return Ok(leave.then_some(Yes::Whatever));
    };
    match serde_json::from_str(shown) {
        Ok(all) => Ok(Some(Yes::To(all))),
        Err(e) => Err(Diagnostic::new(
            ids::FLAGS_DISAGREE,
            format!("--data-agreed-as is not the \"data_asks\" of a refusal: {e}"),
        )),
    }
}

/// Asks about each block of `cfg` whose data would be somewhere else; `Some`: the answer was no, and nothing
/// changes. `run`: of the state folder that the stack starts with. Yes is written down there, for the daemon that starts
/// next. With nobody to answer it refuses (exit 9) unless that was `given`, or typed as `-y`.
pub(crate) fn ask(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    (run, cfg): (&RunDir, &Config),
    given: Option<&Yes>,
) -> Result<Option<Done>, Diagnostic> {
    let moves = moves(run, cfg)?;
    if moves.is_empty() {
        return Ok(None);
    }
    let agreed = given.is_some_and(|yes| yes.covers(&moves)) || (mode.yes && !mode.json);
    if !agreed && mode.json {
        return Err(needs_yes(&moves, "doze up --data-agreed"));
    }
    for m in &moves {
        let _ = writeln!(ctx.err, "{}.", m.said());
    }
    if !agreed {
        if !ctx.interactive() {
            return Err(needs_yes(&moves, "doze up -y"));
        }
        let _ = write!(ctx.err, "Go on? [y/N] ");
        let _ = ctx.err.flush();
        match ctx.host.ask() {
            Some(true) => {}
            Some(false) => {
                let r = Report::new(mode);
                r.say(ctx.out, &mode.out().dim("nothing was changed"));
                return Ok(Some(Done::ok(View::Verbs(r))));
            }
            None => return Err(needs_yes(&moves, "doze up -y")),
        }
    }
    places::accept(run, cfg).map_err(|e| {
        Diagnostic::new(
            ids::HOME_UNUSABLE,
            format!("could not write down where the stack's data is: {e}"),
        )
    })?;
    Ok(None)
}

fn needs_yes(moves: &[Move], fix: &str) -> Diagnostic {
    let blocks: Vec<&str> = moves.iter().map(|m| m.block.as_str()).collect();
    let what = match moves.iter().any(Move::leaves) {
        true => "leave data behind",
        false => "start another version on data that is there",
    };
    let what = format!(
        "{} would {what}, and doze will not guess",
        blocks.join(", ")
    );
    let d = kept(Diagnostic::new(ids::NEEDS_YES, what), moves)
        .note("nothing was stopped or started")
        .fix(fix);
    leaves(d, moves)
}

/// `d`, with what becomes of data that is left behind, if any is.
fn kept(d: Diagnostic, moves: &[Move]) -> Diagnostic {
    match moves.iter().any(Move::leaves) {
        true => d.note(KEPT),
        false => d,
    }
}

/// `d`, with what a program asks about.
fn leaves(mut d: Diagnostic, moves: &[Move]) -> Diagnostic {
    d.more = Some(Box::new(More {
        data_asks: moves.iter().map(Move::said).collect(),
        ..More::default()
    }));
    d
}

/// Refuses for any command but `doze up`, unless it was `given` before.
pub(crate) fn refuse(stack: &Stack, cfg: &Config, given: Option<&Yes>) -> Result<(), Diagnostic> {
    let moves = moves(&stack.run_dir(), cfg)?;
    match places::refusal(&moves) {
        Some(why) if !given.is_some_and(|yes| yes.covers(&moves)) => {
            let d = kept(Diagnostic::new(ids::NEEDS_YES, why), &moves);
            Err(leaves(d.fix("doze up, which asks"), &moves))
        }
        _ => Ok(()),
    }
}

/// `--dry-run`: a step for each.
///
/// # Errors
/// As a start's.
pub(crate) fn steps(plan: &mut Plan, stack: &Stack, cfg: &Config) -> Result<(), Diagnostic> {
    for m in moves(&stack.run_dir(), cfg)?.iter().rev() {
        let what = match m.leaves() {
            true => "ask before its data is left behind",
            false => "ask before another version uses its data",
        };
        plan.step_first(&m.block, Op::Do, what, m.said());
    }
    Ok(())
}

fn moves(run: &RunDir, cfg: &Config) -> Result<Vec<Move>, Diagnostic> {
    places::moves(run, cfg).map_err(|why| {
        Diagnostic::new(ids::HOME_UNUSABLE, why).note("nothing was stopped or started")
    })
}
