//! The part that needs an administrator: one script, one password. What came of it is not read from the script: the
//! machine is looked at again.

use super::found::{Found, Names};
use crate::ctx::{Ctx, Refused};
use crate::machine;
use doze_doctor::leaving;
use doze_names::Error;
use doze_names::setup::{Plan, Shell};

/// How it ended.
#[derive(Debug)]
pub(crate) enum Went {
    /// Every part ran, or there was none.
    Well,
    /// The person closed the prompt, or macOS's dialog for the trust: a no.
    Declined(Refused),
    /// It could not be asked, or a part of it failed: why.
    Badly(String),
}

/// The one script for what `f` found; the link's part only when `link` says so. `None` when nothing needs root.
pub(crate) fn plan(f: &Found, link: bool) -> Result<Option<Plan>, Error> {
    let mut parts = Vec::new();
    if let Some(s) = &f.engine.socket
        && !engine_stays(f)
    {
        let what = format!("give {} back", s.path);
        parts.push(Plan::root(what, Shell::Sh, &s.script));
    }
    if let Some(e) = &f.engine.engine
        && let Some(script) = e.script.as_ref().filter(|_| e.stuck.is_none())
    {
        let what = if !e.others.is_empty() {
            "take you out of the engine's group"
        } else if e.installed {
            "remove the container engine"
        } else {
            "delete the container engine's data"
        };
        parts.push(Plan::root(what, Shell::Sh, script));
    }
    match f.names {
        Names::All => parts.push(f.machine.setup.uninstall_plan()?),
        Names::Home => parts.extend(f.machine.setup.home_plan()),
        Names::Nothing | Names::Kept(_) => {}
    }
    let link = f.link.as_ref().filter(|_| link).map(leaving::Link::plan);
    Ok(leaving::each(&parts, link.as_ref()).filter(|p| {
        ![&p.script, &p.as_user, &p.as_user_before]
            .iter()
            .all(|s| s.trim().is_empty())
    }))
}

/// Whether the engine is somebody else's too, and its place in Docker with it.
pub(crate) fn engine_stays(f: &Found) -> bool {
    f.engine
        .engine
        .as_ref()
        .is_some_and(|e| !e.others.is_empty())
}

/// Runs it behind one prompt.
pub(crate) fn run(ctx: &Ctx<'_>, plan: &Plan) -> Went {
    match ctx.host.privileged(plan, machine::prompt(ctx)) {
        Ok(()) => Went::Well,
        Err(
            r @ (Refused::Cancelled
            | Refused::Dialog {
                after_root: false, ..
            }),
        ) => Went::Declined(r),
        Err(r) => Went::Badly(r.to_string()),
    }
}
