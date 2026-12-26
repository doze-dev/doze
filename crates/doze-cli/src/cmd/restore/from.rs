//! Which backup, and which of its blocks.

use super::Restored;
use crate::cli::data::Restore;
use crate::cmd::backup::{listed, say, shown};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode};
use crate::stack::{Stack, not_in, unique};
use crate::view::View;
use doze_backup::Engine;
use doze_backup::note;
use doze_backup::opened::Opened;
use doze_backup::shelf;
use std::path::Path;

/// A restore of this project that was stopped halfway, and that no daemon has undone yet, is undone before anything
/// else; with `--undo` that is all.
pub(super) fn finish_half_done(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    a: &Restore,
) -> Result<Option<Done>, Diagnostic> {
    let stack = Stack::find(ctx, mode)?;
    let name = stack.loader.shape(&stack.project)?.stack();
    let its = |n: &note::Note| n.stack == name;
    if a.dry.dry_run
        || !note::all(&ctx.home)
            .iter()
            .any(|(_, n)| !n.placed && its(n))
    {
        return Ok(None);
    }
    let mut lines = Vec::new();
    let done = note::finish(&ctx.home, &Engine::of(&ctx.home), its, &mut |l| {
        lines.push(l)
    });
    for l in lines {
        say(ctx, mode, &l);
    }
    let mut blocks = Vec::new();
    for one in done {
        let n = one.map_err(|why| Diagnostic::new(ids::DAEMON_REFUSED, why))?;
        blocks.extend(n.blocks());
    }
    if blocks.is_empty() {
        let busy = "another doze is restoring this project's data right now";
        return Err(Diagnostic::new(ids::DAEMON_REFUSED, busy).fix("try again when it is done"));
    }
    Ok(a.undo.then(|| {
        Done::ok(View::Restored(Restored {
            blocks: unique(&blocks),
            half_done_undone: true,
            ..Restored::default()
        }))
    }))
}

/// The file: the one named, what the last restore replaced, or the newest somebody asked for.
pub(super) fn pick(ctx: &Ctx<'_>, mode: &Mode, a: &Restore) -> Result<Opened, Diagnostic> {
    let bad = |why: String| Diagnostic::new(ids::DAEMON_REFUSED, why).note("nothing was replaced");
    if let Some(from) = &a.from {
        return Opened::at(&ctx.cwd.join(from)).map_err(bad);
    }
    let stack = Stack::find(ctx, mode)?;
    let name = stack.loader.shape(&stack.project)?.stack();
    let all = shelf::all(&ctx.home, &name).map_err(|e| bad(e.to_string()))?;
    let newest = all.into_iter().find(|f| f.before_restore == a.undo);
    let Some(newest) = newest else {
        return Err(if a.undo {
            Diagnostic::new(ids::NOTHING_TO_DO, "no restore of this project to undo")
                .fix("doze backup --list")
        } else {
            let none = format!("there is no backup of {name} on this machine");
            Diagnostic::new(ids::NOTHING_TO_DO, none)
                .fix("doze backup makes one · --from <file> takes one from somewhere else")
        });
    };
    let list = "doze backup --list shows the others, and --from takes one";
    newest.opened.map_err(|why| bad(why).fix(list))
}

/// The blocks to put back, of those the project has; and what is said of the ones it has not.
pub(super) fn blocks_of(
    ctx: &Ctx<'_>,
    mode: &Mode,
    from: &Opened,
    names: &[String],
) -> Result<(Vec<String>, Vec<String>), Diagnostic> {
    let stack = Stack::find(ctx, mode)?;
    let has = crate::cmd::declared::names(&stack.loader.shape(&stack.project)?);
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
        return Ok((unique(names), Vec::new()));
    }
    let (its, not): (Vec<String>, Vec<String>) = holds.into_iter().partition(|n| has.contains(n));
    if its.is_empty() {
        let d = none_fits(from.path(), &not);
        return Err(d.note(format!("the project has {}", listed(&has))));
    }
    let left = |n: String| format!("{n} is in the backup and not in doze.hcl: it is left out");
    Ok((its, not.into_iter().map(left).collect()))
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
