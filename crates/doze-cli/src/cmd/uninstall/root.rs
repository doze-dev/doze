//! The part that needs an administrator: one script, one password. What came of it is not read from the script: the
//! machine is looked at again.

use super::found::{self, Found, Names};
use crate::ctx::{Ctx, Refused};
use crate::machine;
use doze_containers_cli::leaving as engine;
use doze_doctor::leaving;
use doze_names::Error;
use doze_names::setup::{Plan, Shell, shell_quote};
use std::path::{Path, PathBuf};

/// How it ended.
#[derive(Debug)]
pub(crate) enum Went {
    /// Every part ran, or there was none.
    Well,
    /// Nothing was done as root: the person closed the prompt, or macOS's dialog for the trust, or sudo refused. A no.
    Declined(Refused),
    /// A part of it failed: why.
    Badly(String),
}

/// The one script for what `f` found; the link's part only when `link` says so, and the engine's when nothing that may use it
/// runs. `None` when nothing needs root.
pub(crate) fn plan(
    ctx: &Ctx<'_>,
    f: &Found,
    link: bool,
    engine: bool,
) -> Result<Option<Plan>, Error> {
    let mut parts = Vec::new();
    let stuck = f.engine.engine.as_ref().is_some_and(|e| e.stuck.is_some());
    let mut socket = f.engine.socket.as_ref();
    socket = socket.filter(|_| engine && !stuck && !engine_stays(f));
    if let Some(e) = &f.engine.engine
        && let Some(script) = e.script.as_ref().filter(|_| e.stuck.is_none() && engine)
    {
        let what = if engine_stays(f) {
            "take you out of the engine's group"
        } else if e.installed {
            "remove the container engine"
        } else {
            "delete the container engine's data"
        };
        // Whoever stays in the group's place takes nothing away.
        let script = match engine_stays(f) {
            true => script.clone(),
            false => {
                // Docker's place leads to the engine for as long as that is there: it is given back once the engine went.
                let back = socket.take().map(|s| s.script.as_str());
                unless_used(ctx, f) + script + "\n" + back.unwrap_or_default()
            }
        };
        parts.push(Plan::root(what, Shell::Sh, &script));
    }
    if let Some(s) = socket {
        let what = format!("give {} back", s.path);
        parts.insert(0, Plan::root(what, Shell::Sh, &s.script));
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

/// Root's look at what `found` looks at, right before the engine goes: what began while the password was waited for uses it.
/// A project keeps its data, and so its lock, where its doze.hcl says, so its daemon is looked for by what it was started with.
fn unless_used(ctx: &Ctx<'_>, f: &Found) -> String {
    let homes: Vec<&Path> = [&ctx.home]
        .into_iter()
        .chain(&f.homes)
        .map(PathBuf::as_path)
        .collect();
    let proc = shell_quote(&ctx.host.system_file("/proc").display().to_string());
    // In brackets, so that the search is not what it finds.
    let daemon = doze_daemon::ctl::ARG.replacen('_', "[_]", 1);
    engine::unless_copied(&homes)
        + &format!(
            "[ -r {proc}/mounts ] || untold 'the engine'\n\
             for home in {}; do\n\
             looks \"$home/desk\" \"$home/projects\" \"$home\"/projects/* \"$home\"/projects/*/run\n\
             free \"$home/desk/app.lock\" \"$home\"/projects/*/run/doze.daemon.lock\n\
             [ -e \"$home\" ] || continue\n\
             me=$(stat -c %u -- \"$home\") || untold \"$home\"\n\
             for p in $(cd {proc} && grep -lzx -e '{daemon}' [0-9]*/cmdline 2>/dev/null); do\n\
             [ \"$(stat -c %u {proc}/\"$p\" 2>/dev/null)\" != \"$me\" ] || in_use \"a project (pid ${{p%%/*}})\"\n\
             done\ndone\n",
            homes
                .iter()
                .map(|h| shell_quote(&h.display().to_string()))
                .collect::<Vec<_>>()
                .join(" ")
        )
}

/// Whether the engine is somebody else's too, and its place in Docker with it.
pub(crate) fn engine_stays(f: &Found) -> bool {
    found::engine_stays(&f.engine)
}

/// Runs it behind one prompt.
pub(crate) fn run(ctx: &Ctx<'_>, plan: &Plan) -> Went {
    match ctx.host.privileged(plan, machine::prompt(ctx)) {
        Ok(()) => Went::Well,
        Err(r) if r.before_root() => Went::Declined(r),
        Err(r) => Went::Badly(r.to_string()),
    }
}
