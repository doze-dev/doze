//! The shared containers a doze.hcl asks for with other settings than the projects that use them have. `doze up` asks
//! before it stops, starts or wakes anything: change it for all of them, or not. `--change-shared` is that yes from a
//! script; `-y` is not, for it says nothing of other people's projects. A yes to the question covers what the question
//! showed: more than that is asked again. The app shows the question itself, and hands over what it showed
//! (`--change-shared-as`). `doze lint --to-start` and `doze migrate` refuse.

use crate::cmd::report::Report;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, More, ids};
use crate::notice::Notices;
use crate::output::{Done, Mode};
use crate::plan::{Op, Plan};
use crate::view::View;
use doze_config::Config;
use doze_control::{DiffersView, InstanceView, ShareProject};
use doze_daemon::shares::{self, Look, Refusal, Yes};

/// How a refusal leaves the stack.
pub(crate) const UNTOUCHED: &str = "nothing was stopped or started";

/// What was agreed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Agreed {
    /// There is nothing to change.
    Nothing,
    /// The settings of doze.hcl, for every project ([`change`]).
    Change(Yes),
    No,
}

/// What the flags say: `--change-shared`, or `--change-shared-as` with what the app showed.
pub(crate) fn given(change: bool, shown: Option<&str>) -> Result<Option<Yes>, Diagnostic> {
    let Some(shown) = shown else {
        return Ok(change.then_some(Yes::Whatever));
    };
    match serde_json::from_slice(shown.as_bytes()) {
        Ok(all) => Ok(Some(Yes::To(all))),
        Err(e) => Err(Diagnostic::new(
            ids::FLAGS_DISAGREE,
            format!("--change-shared-as is not the \"differs\" of a refusal: {e}"),
        )),
    }
}

/// What this project would get of its shared containers. No program to run a daemon with, and nothing is known: the start
/// itself says so.
fn look(ctx: &Ctx<'_>, cfg: &Config) -> Look {
    match ctx.host.daemon_exe() {
        Some(exe) if any(cfg) => shares::look(cfg, &ctx.home, exe, crate::ctx::VERSION),
        _ => Look::default(),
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

/// Whether the settings may be changed: agreed to before (`given`), or asked of the person here. `note` says how things
/// stand when it is refused. One that is this project's alone is changed unasked; what it then starts without is a notice.
pub(crate) fn agree(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    notices: &mut Notices,
    cfg: &Config,
    given: Option<Yes>,
    note: &str,
) -> Result<Agreed, Diagnostic> {
    if let Some(yes) = given {
        return Ok(if any(cfg) {
            Agreed::Change(yes)
        } else {
            Agreed::Nothing
        });
    }
    let Look {
        refusals: mut all,
        without,
    } = look(ctx, cfg);
    without.into_iter().for_each(|w| notices.add(w));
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
    let shown = differing(cfg, &all);
    for line in what_it_costs(&shown) {
        let _ = writeln!(ctx.err, "{line}.");
    }
    let _ = write!(ctx.err, "{} [y/N] ", question(&all));
    let _ = ctx.err.flush();
    match ctx.host.ask() {
        Some(true) => Ok(Agreed::Change(Yes::To(shown))),
        Some(false) => Ok(Agreed::No),
        None => Err(refused),
    }
}

/// What the change of each costs: once, when it is the same for all of them.
fn what_it_costs(all: &[DiffersView]) -> Vec<String> {
    let costs = |d: &DiffersView| shares::costs(&d.why);
    let first = all.first().map(costs).unwrap_or_default();
    if all.iter().all(|d| costs(d) == first) {
        return vec![format!("To change it, {first}")];
    }
    all.iter()
        .map(|d| format!("To change {}, {}", d.name, costs(d)))
        .collect()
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

/// Does what was `agreed`. `false`: the answer was no, now or to what came since.
pub(crate) fn settle(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    notices: &mut Notices,
    cfg: &Config,
    agreed: Agreed,
    note: &str,
) -> Result<bool, Diagnostic> {
    match agreed {
        Agreed::Nothing => Ok(true),
        Agreed::Change(yes) => change(ctx, mode, notices, cfg, yes, note),
        Agreed::No => Ok(false),
    }
}

/// Changes them for every project, as far as was agreed to, and asks about what has come to it since. `false`: the answer to
/// that was no.
fn change(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    notices: &mut Notices,
    cfg: &Config,
    mut yes: Yes,
    note: &str,
) -> Result<bool, Diagnostic> {
    loop {
        let Some(exe) = ctx.host.daemon_exe() else {
            return Ok(true);
        };
        if let Yes::To(shown) = &yes
            && !mode.quiet
            && !mode.json
        {
            let names: Vec<String> = shown.iter().map(|d| d.name.clone()).collect();
            let line = format!(
                "changing {}: its image is fetched first, if it is not here",
                names_of(&names)
            );
            let _ = writeln!(ctx.err, "{}", mode.err().dim(&line));
        }
        let did = shares::change(cfg, &ctx.home, exe, crate::ctx::VERSION, &yes);
        for line in &did.stays {
            let _ = writeln!(ctx.err, "{line}");
        }
        if yes == Yes::Whatever {
            did.without.into_iter().for_each(|w| notices.add(w));
        }
        let more = match did.refused {
            None => return Ok(true),
            Some(r @ Refusal::Differs { .. }) => r,
            Some(r) => return Err(Diagnostic::new(ids::DAEMON_REFUSED, r.to_string())),
        };
        let changed = names_of(&did.names);
        let note = match changed.as_str() {
            "" => note.to_owned(),
            all => format!("{all} is changed, as was agreed; {note}"),
        };
        if !mode.yes && !mode.json && ctx.interactive() {
            let _ = writeln!(
                ctx.err,
                "There is more to it now than you were asked about."
            );
        }
        yes = match agree(ctx, mode, notices, cfg, None, &note)? {
            Agreed::Change(yes) => yes,
            Agreed::No => return Ok(false),
            // Whoever it was about let go of it meanwhile.
            Agreed::Nothing => Yes::To(differing(cfg, &[more])),
        };
    }
}

/// `a`, `a and b`.
fn names_of(all: &[String]) -> String {
    all.join(" and ")
}

/// Refuses a stack that cannot have the shared containers its doze.hcl asks for; not for settings that `given` says
/// somebody agreed to change.
pub(crate) fn judge(
    ctx: &Ctx<'_>,
    cfg: &Config,
    given: Option<&Yes>,
    note: &str,
) -> Result<(), Diagnostic> {
    let mut all = look(ctx, cfg).refusals;
    all.retain(|r| match r {
        Refusal::Differs { name, differs, .. } => !given.is_some_and(|y| y.covers(name, differs)),
        Refusal::NotAvailable { .. } => true,
    });
    refused(cfg, &all, note).map_or(Ok(()), Err)
}

/// Refuses a doze.hcl with other settings than other projects have, for a command that does not ask.
pub(crate) fn settled(ctx: &Ctx<'_>, cfg: &Config) -> Result<(), Diagnostic> {
    changes(cfg, look(ctx, cfg).refusals, None).map(drop)
}

/// The ones that others use with other settings; refused unless `given` covers them all.
fn changes(
    cfg: &Config,
    mut all: Vec<Refusal>,
    given: Option<&Yes>,
) -> Result<Vec<DiffersView>, Diagnostic> {
    all.retain(|r| matches!(r, Refusal::Differs { .. }));
    let differs = differing(cfg, &all);
    let covered = |d: &DiffersView| given.is_some_and(|y| y.covers(&d.name, &d.why));
    match refused(cfg, &all, UNTOUCHED) {
        Some(no) if !differs.iter().all(covered) => Err(no),
        _ => Ok(differs),
    }
}

/// `--dry-run`: a step for each whose settings would change, or the refusal.
pub(crate) fn steps(
    ctx: &Ctx<'_>,
    plan: &mut Plan,
    notices: &mut Notices,
    cfg: &Config,
    given: Option<&Yes>,
) -> Result<(), Diagnostic> {
    let look = look(ctx, cfg);
    look.without.into_iter().for_each(|w| notices.add(w));
    for d in changes(cfg, look.refusals, given)?.iter().rev() {
        let what = format!("change the shared container {}", d.name);
        let whom = names(&d.why.projects);
        let settings = d.why.settings.join(", ");
        let how = format!("{settings}, for {whom} too; {}", shares::costs(&d.why));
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
        for line in what_it_costs(&differs) {
            d = d.note(line);
        }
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
