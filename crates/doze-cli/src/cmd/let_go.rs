//! The question before the container of another project becomes this one's: it has the same stack name, its folder is
//! there and has no doze.hcl now ([`doze_daemon::container::let_go`]). `doze up` and `doze reset` ask it, before anything
//! is stopped or started. `-y` does not answer it, for it says nothing of other projects: only a person at a terminal does.

use crate::cmd::shares;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode};
use crate::plan::{Op, Plan};
use doze_config::Config;
use doze_containers_cli::BRANCH;
use doze_daemon::container::let_go::{self, Asked, Held};

/// Asks about the containers of the blocks `names` of `cfg`; `Some`: the answer was no, and nothing changes. With nobody
/// to answer it refuses.
pub(crate) fn ask(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    (cfg, names): (&Config, &[String]),
    asked: Asked,
) -> Result<Option<Done>, Diagnostic> {
    let held = let_go::held(cfg, names, asked);
    if held.is_empty() {
        return Ok(None);
    }
    if let Some(h) = held.iter().find(|h| h.runs.is_some()) {
        return Err(runs(h));
    }
    let refused = needs_yes(&held, asked);
    if mode.json || !ctx.interactive() {
        return Err(refused);
    }
    for line in said(&held) {
        let _ = writeln!(ctx.err, "{line}.");
    }
    let _ = write!(
        ctx.err,
        "Let {} go, and take {}? [y/N] ",
        one_or_more(&held, "that project", "those projects"),
        containers(&held)
    );
    let _ = ctx.err.flush();
    match ctx.host.ask() {
        Some(true) => {}
        Some(false) => return Ok(Some(shares::declined(ctx, mode))),
        None => return Err(refused),
    }
    let_go::take(cfg, &held, asked)
        .map_err(|why| Diagnostic::new(ids::DAEMON_REFUSED, why).note(shares::UNTOUCHED))?;
    Ok(None)
}

/// `--dry-run`: a step for each.
pub(crate) fn steps(plan: &mut Plan, cfg: &Config, names: &[String]) {
    for h in let_go::held(cfg, names, Asked::Start).iter().rev() {
        let what = format!("ask whose the container {} is", h.container);
        plan.step_first(&h.block, Op::Do, what, format!("{}; {BRANCH}", h.said));
    }
}

fn said(held: &[Held]) -> Vec<String> {
    let mut out: Vec<String> = held.iter().map(|h| h.said.clone()).collect();
    out.dedup();
    if let Some(last) = out.last_mut() {
        *last = format!("{last}; {BRANCH}");
    }
    out.push(format!(
        "{} {} and its data are its own, and would be this project's from now on",
        one_or_more(held, "the container", "the containers"),
        containers(held),
    ));
    out
}

fn needs_yes(held: &[Held], asked: Asked) -> Diagnostic {
    let what = format!(
        "{} {} not taken: {} used by a project with the same stack name",
        containers(held),
        one_or_more(held, "is", "are"),
        one_or_more(held, "it is", "they are"),
    );
    let d = said(held)
        .into_iter()
        .fold(Diagnostic::new(ids::NEEDS_YES, what), Diagnostic::note);
    let verb = match asked {
        Asked::Start => "doze up",
        Asked::Reset => "doze reset",
    };
    d.note(shares::UNTOUCHED).fix(format!(
            "a `stack` name of its own in this doze.hcl, which starts beside the other, empty; or {verb} at a terminal without -y, which asks"
        ))
}

/// Its daemon would go on starting and stopping what is another's by then.
fn runs(h: &Held) -> Diagnostic {
    let pid = h.runs.unwrap_or_default();
    Diagnostic::new(
        ids::DAEMON_REFUSED,
        format!("{}, and doze still runs its stack (pid {pid})", h.said),
    )
    .note(format!("the container {} is its own", h.container))
    .note(shares::UNTOUCHED)
    .fix("put its doze.hcl back and run doze down there; or give this project a `stack` name of its own")
}

fn containers(held: &[Held]) -> String {
    let all: Vec<&str> = held.iter().map(|h| h.container.as_str()).collect();
    all.join(", ")
}

fn one_or_more<'a>(held: &[Held], one: &'a str, more: &'a str) -> &'a str {
    if held.len() == 1 { one } else { more }
}
