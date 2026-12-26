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
use steps::Steps;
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
    let delete_data = match agreed(ctx, mode, a, &steps)? {
        Agreed::No => {
            let said = words::declined(mode.err());
            let _ = writeln!(ctx.err, "{said}");
            return Ok(Done::ok(View::Silent));
        }
        Agreed::Yes { delete_data } => delete_data,
    };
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
    run::run(ctx, mode, (now, found.files), steps, delete_data)
}

/// The person's answer.
enum Agreed {
    No,
    Yes { delete_data: bool },
}

/// Asks: once for doze, and once more for the data. `--yes` answers the first alone.
fn agreed(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    a: &Uninstall,
    steps: &Steps,
) -> Result<Agreed, Diagnostic> {
    if mode.yes {
        return Ok(Agreed::Yes {
            delete_data: a.delete_data,
        });
    }
    if !ctx.interactive() || mode.json || mode.quiet {
        return Err(Diagnostic::new(
            ids::NEEDS_YES,
            "uninstall takes doze off this computer, and there is no terminal to ask",
        )
        .note("your data stays unless --delete-data is there too")
        .fix("doze uninstall --dry-run shows what goes; doze uninstall --yes does it"));
    }
    let person = ctx.person();
    let list = words::list(steps, person.as_deref(), mode.err());
    let _ = write!(ctx.err, "{list}\nTake doze off this computer? [y/N] ");
    let _ = ctx.err.flush();
    if ctx.host.ask() != Some(true) {
        return Ok(Agreed::No);
    }
    if !a.delete_data && !steps.stays.iter().any(|s| s.data) {
        return Ok(Agreed::Yes { delete_data: false });
    }
    let ask = words::data_question(steps, a.delete_data, person.as_deref(), mode.err());
    let _ = write!(ctx.err, "\n{ask}");
    let _ = ctx.err.flush();
    let typed = ctx.host.read_line().is_some_and(|l| l.trim() == WORD);
    Ok(match (typed, a.delete_data) {
        // Asked for on the command line and not confirmed: a no to all of it.
        (false, true) => Agreed::No,
        (delete_data, _) => Agreed::Yes { delete_data },
    })
}
