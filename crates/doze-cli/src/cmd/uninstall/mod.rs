//! `doze uninstall`: doze off this computer in one command. It looks at what is here, shows it, asks, and takes it away
//! in an order that lets a run that was stopped be run again (docs/port/cli/uninstall.md has the steps and why). Every
//! removal is that of the command that owns it: `down`'s, `doze containers uninstall`'s, `default --undo`'s,
//! `dns-setup --uninstall`'s.

mod app;
mod backups;
mod daemons;
mod delete;
mod files;
mod found;
mod in_project;
mod layout;
mod ours;
mod own_folder;
mod programs;
mod root;
mod run;
mod steps;
mod words;

use crate::cli::setup::Uninstall;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode, Outcome};
use crate::view::View;
use steps::{Step, Steps};
pub(crate) use words::Report;

/// The word that has the data deleted, as `doze containers uninstall --delete-data` asks for it.
const WORD: &str = "delete";

pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Uninstall) -> Outcome {
    let found = found::look(ctx, a.delete_data);
    let steps = steps::steps(&found, &ctx.home, a.delete_data);
    if a.dry_run {
        let script = root::plan(ctx, &found, true, true).map_err(|e| crate::machine::failed(&e))?;
        let report = Report::dry(steps, script.map(|p| p.script), ctx.person(), a.delete_data);
        return Ok(Done::ok(View::Uninstalled(Box::new(report))));
    }
    if steps.goes.is_empty() {
        return Ok(Done::ok(View::Uninstalled(Box::new(Report::nothing(
            steps,
            ctx.person(),
        )))));
    }
    if let Some(who) = found.unplaced.first() {
        return Err(words::unplaced(who));
    }
    let mut shown = Shown {
        files: found.files.clone(),
        steps,
        delete_data: a.delete_data,
    };
    if !agreed(ctx, mode, &mut shown)? {
        let said = words::declined(mode.err());
        let _ = writeln!(ctx.err, "{said}");
        return Ok(Done::ok(View::Silent));
    }
    let delete_data = shown.delete_data;
    // The question may have waited for hours: what goes is worked out again, and what started meanwhile was never shown.
    let now = found::look(ctx, delete_data);
    if let Some(who) = now.unplaced.first() {
        return Err(words::unplaced(who));
    }
    let new = now.started_since(&found);
    if !new.is_empty() {
        return Err(words::started(&new));
    }
    let steps = steps::steps(&now, &ctx.home, delete_data);
    let new = steps.not_in(&shown.steps);
    if !new.is_empty() {
        return Err(words::not_shown(&new, delete_data));
    }
    run::run(ctx, mode, (now, shown.files), steps, delete_data)
}

/// What the person was shown, and says yes to.
struct Shown {
    steps: Steps,
    /// The home's files as they were then.
    files: files::Files,
    delete_data: bool,
}

/// Asks: once for doze, and once more for the data. `--yes` answers the first alone, and what goes is listed all the same.
/// Whether it is a yes; `shown` is then what
/// it was given for.
fn agreed(ctx: &mut Ctx<'_>, mode: &Mode, shown: &mut Shown) -> Result<bool, Diagnostic> {
    let person = ctx.person();
    let list = words::list(&shown.steps, person.as_deref(), mode.err());
    if mode.yes {
        // The document has the list in it.
        if !mode.json && !mode.quiet {
            let _ = writeln!(ctx.err, "{list}");
        }
        return Ok(true);
    }
    if !ctx.interactive() || mode.json || mode.quiet {
        return Err(Diagnostic::new(
            ids::NEEDS_YES,
            "uninstall takes doze off this computer, and there is no terminal to ask",
        )
        .note("your data stays unless --delete-data is there too")
        .fix("doze uninstall --dry-run shows what goes; doze uninstall --yes does it"));
    }
    let _ = write!(ctx.err, "{list}\nTake doze off this computer? [y/N] ");
    let _ = ctx.err.flush();
    if ctx.host.ask() != Some(true) {
        return Ok(false);
    }
    let asked_for = shown.delete_data;
    if !asked_for {
        if !shown.steps.stays.iter().any(|s| s.data) {
            return Ok(true);
        }
        // The data is looked at anew, as it is deleted: whose the engine's volumes are is asked for that alone.
        let data = found::look(ctx, true);
        let all = steps::steps(&data, &ctx.home, true);
        let mut goes = all.goes;
        goes.retain(|g| g.step == Step::Data);
        if goes.is_empty() {
            return Ok(true);
        }
        shown.steps.goes.extend(goes);
        shown.steps.volumes = all.volumes;
        shown.files = data.files;
    }
    let ask = words::data_question(&shown.steps, asked_for, person.as_deref(), mode.err());
    let _ = write!(ctx.err, "\n{ask}");
    let _ = ctx.err.flush();
    shown.delete_data = ctx.host.read_line().is_some_and(|l| l.trim() == WORD);
    // Asked for on the command line and not confirmed: a no to all of it.
    Ok(shown.delete_data || !asked_for)
}
