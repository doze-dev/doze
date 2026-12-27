//! The question before a stack's data is left behind in another place: `shared` turned on or off for a container, or
//! another name for a shared one ([`doze_daemon::places`]). `doze up` asks it before it stops anything. Every other
//! command that would start the stack's daemon on such a doze.hcl refuses, and names `doze up`.

use crate::cmd::report::Report;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode};
use crate::plan::{Op, Plan};
use crate::stack::Stack;
use crate::view::View;
use doze_config::Config;
use doze_daemon::places::{self, Move};

const KEPT: &str = "doze deletes nothing here: the data left behind stays until you reset it";

/// Asks about each block of `cfg` whose data would be somewhere else; `Some`: the answer was no, and nothing
/// changes. Yes is written down, for
/// the daemon that starts next. With nobody to answer it refuses (exit 9) unless `-y` was given.
pub(crate) fn ask(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    (stack, cfg): (&Stack, &Config),
) -> Result<Option<Done>, Diagnostic> {
    let moves = moves(stack, cfg)?;
    if moves.is_empty() {
        return Ok(None);
    }
    let said: Vec<String> = moves.iter().map(Move::said).collect();
    for line in &said {
        let _ = writeln!(ctx.err, "{line}.");
    }
    if !mode.yes {
        if !ctx.interactive() || mode.json {
            return Err(needs_yes(&moves));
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
            None => return Err(needs_yes(&moves)),
        }
    }
    places::accept(&stack.run_dir(), cfg).map_err(|e| {
        Diagnostic::new(
            ids::HOME_UNUSABLE,
            format!("could not write down where the stack's data is: {e}"),
        )
    })?;
    Ok(None)
}

fn needs_yes(moves: &[Move]) -> Diagnostic {
    let blocks: Vec<&str> = moves.iter().map(|m| m.block.as_str()).collect();
    let what = format!(
        "{} would leave data behind, and doze will not guess",
        blocks.join(", ")
    );
    Diagnostic::new(ids::NEEDS_YES, what)
        .note(KEPT)
        .note("nothing was stopped or started")
        .fix("doze up -y")
}

/// Refuses for any command but `doze up`.
pub(crate) fn refuse(stack: &Stack, cfg: &Config) -> Result<(), Diagnostic> {
    let moves = moves(stack, cfg)?;
    match places::refusal(&moves) {
        Some(why) => Err(Diagnostic::new(ids::NEEDS_YES, why)
            .note(KEPT)
            .fix("doze up, which asks")),
        None => Ok(()),
    }
}

/// `--dry-run`: a step for each.
///
/// # Errors
/// As a start's.
pub(crate) fn steps(plan: &mut Plan, stack: &Stack, cfg: &Config) -> Result<(), Diagnostic> {
    for m in moves(stack, cfg)?.iter().rev() {
        let what = "ask before its data is left behind";
        plan.step_first(&m.block, Op::Do, what, m.said());
    }
    Ok(())
}

fn moves(stack: &Stack, cfg: &Config) -> Result<Vec<Move>, Diagnostic> {
    places::moves(&stack.run_dir(), cfg).map_err(|why| {
        Diagnostic::new(ids::HOME_UNUSABLE, why).note("nothing was stopped or started")
    })
}
