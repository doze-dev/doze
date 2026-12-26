//! A restore of this project that was stopped halfway, found by the next one: undone before anything else.
//!
//! | Who has it                                 | Then                                                        |
//! |--------------------------------------------|-------------------------------------------------------------|
//! | nobody                                     | this puts the old data back                                 |
//! | doze, which puts the old data back         | this waits until it has, however long that takes            |
//! | a `doze restore` that lives, or is stopped | refused: it is said who                                     |
//! | nobody any more: the old data is back      | the same as if this had done it                             |

use super::Restored;
use crate::cli::data::Restore;
use crate::cmd::backup::{folder_of, say};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode};
use crate::stack::{Stack, unique};
use crate::view::View;
use doze_backup::Engine;
use doze_backup::note::{self, Note};
use std::path::{Path, PathBuf};
use std::time::Duration;

const LOOKS_EVERY: Duration = Duration::from_millis(100);

/// One that no daemon has undone yet; with `--undo` that is all. When it cannot be, only another backup named with
/// `--from` goes over it.
pub(super) fn finish(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    a: &Restore,
) -> Result<Option<Done>, Diagnostic> {
    let stack = Stack::find(ctx, mode)?;
    let cfg = stack.loader.shape(&stack.project)?;
    let project = folder_of(&cfg);
    // One of another folder that is about the same containers is the daemon's to undo, when it starts.
    let its = |n: &Note| n.is_of(&project);
    let mut found = note::readable(&ctx.home);
    found.retain(|(_, n)| !n.placed && its(n));
    if a.dry.dry_run || found.is_empty() {
        return Ok(None);
    }
    let Undone { blocks, not } = undone(ctx, mode, &its, &found)?;
    for why in not {
        if a.from.is_none() {
            return Err(Diagnostic::new(ids::DAEMON_REFUSED, why));
        }
        say(ctx, mode, &why);
    }
    Ok((a.undo && !blocks.is_empty()).then(|| {
        Done::ok(View::Restored(Restored {
            blocks: unique(&blocks),
            half_done_undone: true,
            ..Restored::default()
        }))
    }))
}

#[derive(Default)]
struct Undone {
    /// Those that have their old data again.
    blocks: Vec<String>,
    /// Why others have not.
    not: Vec<String>,
}

/// The `found`, once this or another doze has put the old data back, or could not.
fn undone(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    its: &impl Fn(&Note) -> bool,
    found: &[(PathBuf, Note)],
) -> Result<Undone, Diagnostic> {
    let mut waits = false;
    loop {
        let mut lines = Vec::new();
        let done = note::finish(&ctx.home, &Engine::of(&ctx.home), its, &mut |l| {
            lines.push(l)
        });
        for l in lines {
            say(ctx, mode, &l);
        }
        if !done.is_empty() {
            let mut out = Undone::default();
            for one in done {
                match one {
                    Ok(n) => out.blocks.extend(n.blocks()),
                    Err(not) => out.not.push(not.why),
                }
            }
            return Ok(out);
        }
        if note::putting_back(&ctx.home, its) {
            if !waits {
                let by = note::busy(&ctx.home, its).unwrap_or_default();
                say(ctx, mode, &by);
            }
            waits = true;
            // Ctrl-C ends this as it ends any program: it holds nothing.
            std::thread::sleep(LOOKS_EVERY);
            continue;
        }
        let who = note::busy(&ctx.home, its);
        if who.is_none() && found.iter().all(|(path, n)| is_back(path, n)) {
            let blocks = found.iter().flat_map(|(_, n)| n.blocks()).collect();
            let not = Vec::new();
            return Ok(Undone { blocks, not });
        }
        // It may have ended in the moment since.
        let who = who.unwrap_or_else(|| "another `doze restore` has just ended".into());
        return Err(Diagnostic::new(ids::DAEMON_REFUSED, who)
            .note("nothing was replaced")
            .fix("run it again when that is done"));
    }
}

/// The old data of the note that was at `path` is back: only then does the backup it came from go with the note.
fn is_back(path: &Path, n: &Note) -> bool {
    !path.exists() && n.kept.as_ref().is_some_and(|k| !k.exists())
}
