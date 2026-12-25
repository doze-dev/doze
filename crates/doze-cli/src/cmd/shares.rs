//! The shared containers a doze.hcl asks for with other settings than the projects that use them have. `doze up` asks
//! before it stops, starts or wakes anything: change it for all of them, or not. `--change-shared` is that yes from a
//! script; `-y` is not, for it says nothing of other people's projects. `doze lint --to-start` and `doze migrate` refuse.

use crate::cmd::report::Report;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, More, ids};
use crate::output::{Done, Mode};
use crate::plan::{Op, Plan};
use crate::view::View;
use doze_config::Config;
use doze_control::{DiffersView, InstanceView, ShareProject};
use doze_daemon::shares::{self, Refusal};

/// How a refusal leaves the stack.
pub(crate) const UNTOUCHED: &str = "nothing was stopped or started";

/// What changing one costs, whatever its settings: it is made again, on the volumes it has.
const COSTS: &str =
    "it is made again and keeps its volumes; what was written in it outside them is deleted";

/// What was agreed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Agreed {
    /// There is nothing to change.
    Nothing,
    /// The settings of doze.hcl, for every project ([`change`]).
    Change,
    No,
}

/// Why this project would not get its shared containers, one for each that it cannot have. No program to run a daemon
/// with, and nothing is known: the start itself says so.
fn refusals(ctx: &Ctx<'_>, cfg: &Config) -> Vec<Refusal> {
    match ctx.host.daemon_exe() {
        Some(exe) if any(cfg) => shares::refusals(cfg, &ctx.home, exe, crate::ctx::VERSION),
        _ => Vec::new(),
    }
}

/// Why the stack that runs has to start again to reach its shared containers, whose instances are `now`: one for each that
/// it was told another address of.
pub(crate) fn moved(ctx: &Ctx<'_>, cfg: &Config, now: &[InstanceView]) -> Vec<String> {
    match ctx.host.daemon_exe() {
        Some(exe) if any(cfg) => shares::moved(cfg, &ctx.home, exe, crate::ctx::VERSION, now),
        _ => Vec::new(),
    }
}

fn any(cfg: &Config) -> bool {
    cfg.instances.iter().any(|i| i.shared().is_some())
}

/// Whether the settings may be changed: agreed to by `--change-shared` (`given`), or asked of the person here. `note` says
/// how things stand when it is refused.
pub(crate) fn agree(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    cfg: &Config,
    given: bool,
    note: &str,
) -> Result<Agreed, Diagnostic> {
    if given {
        return Ok(if any(cfg) {
            Agreed::Change
        } else {
            Agreed::Nothing
        });
    }
    let mut all = refusals(ctx, cfg);
    // One that cannot be had for another reason is said by the daemon as it is asked for.
    all.retain(|r| matches!(r, Refusal::Differs { .. }));
    let Some(refused) = refused(cfg, &all, note) else {
        return Ok(Agreed::Nothing);
    };
    if mode.yes || mode.json || !ctx.interactive() {
        return Err(refused);
    }
    for r in &all {
        let _ = writeln!(ctx.err, "{r}.");
    }
    let _ = writeln!(ctx.err, "To change it, {COSTS}.");
    let _ = write!(ctx.err, "{} [y/N] ", question(&all));
    let _ = ctx.err.flush();
    match ctx.host.ask() {
        Some(true) => Ok(Agreed::Change),
        Some(false) => Ok(Agreed::No),
        None => Err(refused),
    }
}

/// What is said after a no.
pub(crate) fn declined(ctx: &mut Ctx<'_>, mode: &Mode) -> Done {
    let r = Report::new(mode);
    r.say(ctx.out, &mode.out().dim("nothing was changed"));
    Done::ok(View::Verbs(r))
}

fn question(all: &[Refusal]) -> String {
    match all {
        [Refusal::Differs { differs, .. }] => match differs.projects.as_slice() {
            [one] => format!("{} uses it too: change it for both?", one.name),
            _ => "Change it for all of them?".to_owned(),
        },
        _ => "Change them for every project that uses them?".to_owned(),
    }
}

/// Changes them for every project, as was agreed to.
pub(crate) fn change(ctx: &mut Ctx<'_>, cfg: &Config) -> Result<(), Diagnostic> {
    let Some(exe) = ctx.host.daemon_exe() else {
        return Ok(());
    };
    let changed = shares::change(cfg, &ctx.home, exe, crate::ctx::VERSION);
    let stays = changed.map_err(|r| {
        let d = Diagnostic::new(ids::DAEMON_REFUSED, r.to_string());
        match r.fix() {
            fix if fix.is_empty() => d,
            fix => d.fix(fix),
        }
    })?;
    for line in stays {
        let _ = writeln!(ctx.err, "{line}");
    }
    Ok(())
}

/// Refuses a stack that cannot have the shared containers its doze.hcl asks for; with `change`, not for settings, which
/// somebody agreed to change.
pub(crate) fn judge(
    ctx: &Ctx<'_>,
    cfg: &Config,
    change: bool,
    note: &str,
) -> Result<(), Diagnostic> {
    let mut all = refusals(ctx, cfg);
    all.retain(|r| !(change && matches!(r, Refusal::Differs { .. })));
    refused(cfg, &all, note).map_or(Ok(()), Err)
}

/// Refuses a doze.hcl with other settings than other projects have, for a command that does not ask.
pub(crate) fn settled(ctx: &Ctx<'_>, cfg: &Config) -> Result<(), Diagnostic> {
    let mut all = refusals(ctx, cfg);
    all.retain(|r| matches!(r, Refusal::Differs { .. }));
    refused(cfg, &all, UNTOUCHED).map_or(Ok(()), Err)
}

/// `--dry-run`: a step for each whose settings would change, or the refusal.
pub(crate) fn steps(
    ctx: &Ctx<'_>,
    plan: &mut Plan,
    cfg: &Config,
    change: bool,
) -> Result<(), Diagnostic> {
    if !change {
        return settled(ctx, cfg);
    }
    let all = refusals(ctx, cfg);
    for d in differing(cfg, &all).iter().rev() {
        let what = format!("change the shared container {}", d.name);
        let whom = names(&d.why.projects);
        let how = format!("{}, for {whom} too; {COSTS}", d.why.settings.join(", "));
        plan.step_first(&d.instance, Op::Do, what, how);
    }
    Ok(())
}

/// `refusals` as one error; `None` when there are none.
fn refused(cfg: &Config, refusals: &[Refusal], note: &str) -> Option<Diagnostic> {
    let first = refusals.first()?;
    let all: Vec<String> = refusals.iter().map(ToString::to_string).collect();
    let mut d = Diagnostic::new(ids::DAEMON_REFUSED, all.join("; ")).note(note);
    let differs = differing(cfg, refusals);
    if !differs.is_empty() {
        d = d.note(
            "`doze up --change-shared` changes it for every project that uses it; -y does not",
        );
        d = d.note(COSTS);
        d.more = Some(Box::new(More {
            differs,
            ..More::default()
        }));
    }
    Some(match first.fix() {
        fix if fix.is_empty() => d,
        fix => d.fix(fix),
    })
}

/// The ones that differ, as `--json` gives them.
fn differing(cfg: &Config, refusals: &[Refusal]) -> Vec<DiffersView> {
    let instance = |block: &str| {
        let is = |name: &&String| block == format!("container {name:?}");
        let mut names = cfg.instances.iter().map(|i| &i.name);
        names.find(is).cloned().unwrap_or_default()
    };
    refusals
        .iter()
        .filter_map(|r| match r {
            Refusal::Differs {
                block,
                name,
                differs,
                ..
            } => Some(DiffersView {
                instance: instance(block),
                name: name.clone(),
                why: differs.clone(),
            }),
            Refusal::NotAvailable { .. } => None,
        })
        .collect()
}

/// `a`, `a and b`, `a, b and c`.
fn names(all: &[ShareProject]) -> String {
    let all: Vec<&str> = all.iter().map(|p| p.name.as_str()).collect();
    match all.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => all.concat(),
    }
}
