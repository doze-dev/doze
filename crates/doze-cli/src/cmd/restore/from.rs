//! Which backup, and which of its blocks.

use crate::cli::data::Restore;
use crate::cmd::backup::{folder_of, listed, shown};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::Mode;
use crate::stack::{Stack, not_in, unique};
use doze_backup::opened::Opened;
use doze_backup::shelf;
use doze_config::Config;
use std::path::Path;

/// The file: the one named, what the last restore in this folder replaced, or the newest somebody asked for. That one is of
/// this folder's project when there is any; else of one of the same name in another folder, which a script has to name.
pub(super) fn pick(ctx: &Ctx<'_>, mode: &Mode, a: &Restore) -> Result<Opened, Diagnostic> {
    let bad = |why: String| Diagnostic::new(ids::DAEMON_REFUSED, why).note("nothing was replaced");
    if let Some(from) = &a.from {
        return Opened::at(&ctx.cwd.join(from)).map_err(bad);
    }
    let stack = Stack::find(ctx, mode)?;
    let cfg = stack.loader.shape(&stack.project)?;
    let (name, project) = (cfg.stack(), folder_of(&cfg));
    let mut all = shelf::all(&ctx.home, &name).map_err(|e| bad(e.to_string()))?;
    all.retain(|f| f.before_restore == a.undo);
    // One that does not read may be the one that is meant.
    let its = all.iter().position(|f| f.is_of(&project) != Some(false));
    if let Some(its) = its {
        let list = "doze backup --list shows the others, and --from takes one";
        return all
            .swap_remove(its)
            .opened
            .map_err(|why| bad(why).fix(list));
    }
    let elses = all.into_iter().next();
    let taken = elses.as_ref().map(|f| {
        let at = shown(&f.path);
        let whose = format!("{at} is of a project {name} in another folder");
        (whose, format!("--from {at} takes it"))
    });
    match (elses, taken) {
        (Some(f), Some((whose, way))) if !a.undo => match mode.yes && !a.dry.dry_run {
            true => Err(Diagnostic::new(ids::NEEDS_YES, whose)
                .note("nothing was replaced: there is no backup of the project in this folder")
                .fix(way)),
            false => f.opened.map_err(bad),
        },
        (_, taken) if a.undo => {
            let none = "no restore of the project in this folder to undo";
            let none = Diagnostic::new(ids::NOTHING_TO_DO, none);
            Err(match taken {
                Some((whose, way)) => none.note(whose).fix(way),
                None => none.fix("doze backup --list"),
            })
        }
        _ => {
            let none = format!("there is no backup of {name} on this machine");
            Err(Diagnostic::new(ids::NOTHING_TO_DO, none)
                .fix("doze backup makes one · --from <file> takes one from somewhere else"))
        }
    }
}

/// The blocks to put back, of those the project has; what is said of the ones it has not; and the project, as its
/// doze.hcl is now.
pub(super) fn blocks_of(
    ctx: &Ctx<'_>,
    mode: &Mode,
    from: &Opened,
    names: &[String],
) -> Result<(Vec<String>, Vec<String>, Config), Diagnostic> {
    let stack = Stack::find(ctx, mode)?;
    let cfg = stack.loader.shape(&stack.project)?;
    let has = crate::cmd::declared::names(&cfg);
    let holds: Vec<String> = from
        .manifest
        .blocks
        .iter()
        .map(|b| b.name.clone())
        .collect();
    for n in unique(names) {
        if !has.contains(&n) {
            return Err(not_in(&has, &n));
        }
        if !holds.contains(&n) {
            return Err(Diagnostic::new(
                ids::NOTHING_TO_DO,
                format!("{} has no data of {n}", shown(from.path())),
            )
            .note(format!("it has {}", listed(&holds))));
        }
    }
    if !names.is_empty() {
        return Ok((unique(names), Vec::new(), cfg));
    }
    let (its, not): (Vec<String>, Vec<String>) = holds.into_iter().partition(|n| has.contains(n));
    if its.is_empty() {
        let d = none_fits(from.path(), &not);
        return Err(d.note(format!("the project has {}", listed(&has))));
    }
    let left = |n: String| format!("{n} is in the backup and not in doze.hcl: it is left out");
    Ok((its, not.into_iter().map(left).collect(), cfg))
}

fn none_fits(path: &Path, holds: &[String]) -> Diagnostic {
    let what = match holds {
        [] => format!("{} has no data in it", shown(path)),
        some => format!(
            "{} has data of {}, and doze.hcl has no block of such a name",
            shown(path),
            listed(some)
        ),
    };
    Diagnostic::new(ids::NOTHING_TO_DO, what)
}
