//! The question before a stack's data is left behind in another place: `shared` turned on or off for a container, or
//! another version of a shared one ([`doze_daemon::places`]). `doze up` asks it before it stops anything. Every other
//! command that would start the stack's daemon on such a doze.hcl refuses, and names `doze up`.

use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::Mode;
use crate::plan::{Op, Plan};
use crate::stack::Stack;
use doze_config::Config;
use doze_daemon::places::{self, Move};

const KEPT: &str = "doze deletes nothing here: the data left behind stays until you reset it";

/// Asks about each block of `cfg` whose data would be somewhere else; `false`: the answer was no. Yes is written down, for
/// the daemon that starts next. With nobody to answer it refuses (exit 9) unless `-y` was given.
pub(crate) fn ask(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    (stack, cfg): (&Stack, &Config),
) -> Result<bool, Diagnostic> {
    let moves = places::moves(&stack.run_dir(), cfg);
    if moves.is_empty() {
        return Ok(true);
    }
    let said: Vec<String> = moves.iter().map(|m| m.said(&cfg.stack())).collect();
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
            Some(false) => return Ok(false),
            None => return Err(needs_yes(&moves)),
        }
    }
    places::accept(&stack.run_dir(), cfg).map_err(|e| {
        Diagnostic::new(
            ids::HOME_UNUSABLE,
            format!("could not write down where the stack's data is: {e}"),
        )
    })?;
    Ok(true)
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
    let moves = places::moves(&stack.run_dir(), cfg);
    match places::refusal(&moves, &cfg.stack()) {
        Some(why) => Err(Diagnostic::new(ids::NEEDS_YES, why)
            .note(KEPT)
            .fix("doze up, which asks")),
        None => Ok(()),
    }
}

/// `--dry-run`: a step for each.
pub(crate) fn steps(plan: &mut Plan, stack: &Stack, cfg: &Config) {
    for m in places::moves(&stack.run_dir(), cfg).iter().rev() {
        let what = "ask before its data is left behind";
        plan.step_first(&m.block, Op::Do, what, m.said(&cfg.stack()));
    }
}
