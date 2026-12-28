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

const OTHERS: &str = "doze backup --list shows the others, and --from takes one";

/// A backup, and which of its blocks are still to be put back, when that is not all of them.
pub(super) struct Picked {
    pub(super) from: Opened,
    pub(super) left: Option<Vec<String>>,
}

impl Picked {
    fn whole(from: Opened) -> Picked {
        Picked { from, left: None }
    }
}

/// The file: the one named, what the last restore in this folder replaced, or the newest somebody asked for. That one is of
/// this folder's project when there is any; else of one of the same name in another folder, which a script has to name.
pub(super) fn pick(ctx: &Ctx<'_>, mode: &Mode, a: &Restore) -> Result<Picked, Diagnostic> {
    let bad = |why: String| Diagnostic::new(ids::DAEMON_REFUSED, why).note("nothing was replaced");
    if let Some(from) = &a.from {
        return Opened::at(&ctx.cwd.join(from))
            .map(Picked::whole)
            .map_err(bad);
    }
    let stack = Stack::find(ctx, mode)?;
    let cfg = stack.loader.shape(&stack.project)?;
    let (name, project) = (cfg.stack(), folder_of(&cfg));
    let mut all = shelf::all(&ctx.home, &name).map_err(|e| bad(e.to_string()))?;
    if a.undo {
        return undo(all, (&cfg, &project), a, bad);
    }
    all.retain(|f| !f.before_restore);
    // One that does not read may be the one that is meant.
    let its = all.iter().position(|f| f.is_of(&project) != Some(false));
    if let Some(its) = its {
        let its = all.swap_remove(its).opened;
        return its.map(Picked::whole).map_err(|why| bad(why).fix(OTHERS));
    }
    let elses = all.into_iter().next();
    let taken = elses.as_ref().map(|f| {
        let at = shown(&f.path);
        let whose = format!("{at} is of a project {name} in another folder");
        (whose, format!("--from {at} takes it"))
    });
    match (elses, taken) {
        (Some(f), Some((whose, way))) => match mode.yes && !a.dry.dry_run {
            true => Err(Diagnostic::new(ids::NEEDS_YES, whose)
                .note("nothing was replaced: there is no backup of the project in this folder")
                .fix(way)),
            false => f.opened.map(Picked::whole).map_err(bad),
        },
        _ => {
            let none = format!("there is no backup of {name} on this machine");
            Err(Diagnostic::new(ids::NOTHING_TO_DO, none)
                .fix("doze backup makes one · --from <file> takes one from somewhere else"))
        }
    }
}

/// What the last restore replaced that was not undone since: of the blocks that are named, or of any.
fn undo(
    all: Vec<shelf::Found>,
    (cfg, project): (&Config, &Path),
    a: &Restore,
    bad: impl Fn(String) -> Diagnostic,
) -> Result<Picked, Diagnostic> {
    let has = crate::cmd::declared::names(cfg);
    let named = unique(&a.names);
    let wanted = |b: &str| match named.is_empty() {
        true => has.iter().any(|h| h == b),
        false => named.iter().any(|n| n == b),
    };
    let elses = all
        .iter()
        .find(|f| f.before_restore && f.is_of(project) == Some(false));
    let elses = elses.map(|f| shown(&f.path));
    if let Some(shelf::ToUndo { found, blocks }) = shelf::to_undo(all, project, wanted) {
        let from = found.opened.map_err(|why| bad(why).fix(OTHERS))?;
        let (its, not): (Vec<String>, Vec<String>) =
            named.into_iter().partition(|n| blocks.contains(n));
        if !not.is_empty() {
            let what = format!(
                "the last restore of {} was not one of {} too",
                listed(&its),
                listed(&not)
            );
            return Err(bad(what).fix("undo them one at a time: doze restore --undo <name>"));
        }
        return Ok(Picked {
            from,
            left: Some(blocks),
        });
    }
    let of = match named.is_empty() {
        true => "the project in this folder".to_owned(),
        false => format!("{} in this folder", listed(&named)),
    };
    let none = format!("no restore of {of} to undo");
    let none = Diagnostic::new(ids::NOTHING_TO_DO, none);
    Err(match elses {
        Some(at) => none
            .note(format!(
                "{at} is of a project {} in another folder",
                cfg.stack()
            ))
            .fix(format!("--from {at} takes it")),
        None => none.fix(OTHERS),
    })
}

/// The blocks to put back, of those the project has; what is said of the ones it has not; and the project, as its
/// doze.hcl is now.
pub(super) fn blocks_of(
    ctx: &Ctx<'_>,
    mode: &Mode,
    (from, left): (&Opened, Option<&[String]>),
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
        .filter(|n| left.is_none_or(|left| left.contains(n)))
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
