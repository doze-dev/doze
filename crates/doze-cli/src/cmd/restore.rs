//! `doze restore [block…]`: a backup's data back in its places. Everything that can say no does so before anything is
//! stopped; then what is there now goes into a backup of its own, and from the note that is written next until the new
//! data is all in place, the old data is the truth (`doze_backup::note`).

mod fits;
mod from;
mod half_done;
mod place;
mod shared_settings;
mod steps;

use crate::cli::data::Restore;
use crate::cmd::backup::{
    self, Blocks, Copy, To, again, gather, listed, room, say, shown, size, taken_ago,
};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::notice::Notices;
use crate::output::{Done, Mode, Outcome};
use crate::paint::Paint;
use crate::plan::{Op, Plan};
use crate::view::View;
use doze_backup::manifest::{self, Manifest};
use doze_backup::opened::Opened;
use doze_backup::shelf;
use doze_config::Config;
use doze_daemon::container::series;
use serde::Serialize;
use std::path::PathBuf;

/// A backup, and the blocks of the project that some of it is put back into.
struct Wanted {
    from: Opened,
    blocks: Blocks,
    /// What is not done, each a sentence.
    notes: Vec<String>,
    /// What the blocks have now is half replaced, by a restore that was stopped and cannot be undone: there is nothing to
    /// keep of it, and no way back.
    lost: bool,
}

impl Wanted {
    fn of(&self, block: &str) -> Option<&manifest::Block> {
        self.from.manifest.block(block)
    }

    fn names(&self) -> Vec<String> {
        self.blocks.all.iter().map(|b| b.name.clone()).collect()
    }

    /// Whose the backup is, when it is not of this folder's project.
    fn elses(&self) -> Option<String> {
        let m = &self.from.manifest;
        if m.project != self.blocks.stack {
            Some(format!("of the project {}", m.project))
        } else if m.folder != Manifest::word_of(&self.blocks.project) {
            Some(format!("of a project {} in another folder", m.project))
        } else {
            None
        }
    }

    /// The shared containers among them that other projects use, each with those.
    fn of_others(&self) -> Vec<(&backup::Block, Vec<String>)> {
        let with = |b| {
            let b: &backup::Block = b;
            (b, b.others(&self.blocks.project))
        };
        let all = self.blocks.all.iter().map(with);
        all.filter(|(_, others)| !others.is_empty()).collect()
    }

    /// Bytes the blocks have now, and bytes they are to have.
    fn bytes(&self) -> (u64, u64) {
        let new = |b: &backup::Block| self.of(&b.name).map_or(0, manifest::Block::bytes);
        let old = if self.lost { 0 } else { self.blocks.bytes() };
        (old, self.blocks.all.iter().map(new).sum())
    }
}

pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Restore, notices: &mut Notices) -> Outcome {
    if let Some(done) = half_done::finish(ctx, mode, a)? {
        return Ok(done);
    }
    let from::Picked { from, left } = from::pick(ctx, mode, a)?;
    let names = from::blocks_of(ctx, mode, (&from, left.as_deref()), &a.names)?;
    let cfg = &names.2;
    let blocks = gather(ctx, mode, &names.0, "doze restore")?;
    let mut wanted = Wanted {
        from,
        blocks,
        notes: names.1,
        lost: false,
    };
    fits::check(&mut wanted, a, cfg)?;
    shared_settings::all_down(ctx, &wanted, a)?;
    wanted.lost = fits::lost(&wanted, a)?;
    if a.dry.dry_run {
        return Ok(Done::ok(View::Plan(plan(&wanted, a, cfg))));
    }
    fits::whole(&wanted)?;
    let (old, new) = wanted.bytes();
    let _begun = backup::begun(ctx)?;
    // The old data is kept, and the new is unpacked beside a folder before the old one goes.
    let stack = &wanted.blocks.stack;
    let unusable = |e: std::io::Error| {
        let what = format!("the folder of the backups: {e}");
        Diagnostic::new(ids::HOME_UNUSABLE, what)
    };
    let shelf = shelf::made(&ctx.home, stack).map_err(unusable)?;
    let Some(_alone) = shelf::alone(&ctx.home, stack).map_err(unusable)? else {
        let busy = format!("another `doze restore` of {stack} is under way");
        return Err(Diagnostic::new(ids::DAEMON_REFUSED, busy)
            .note("nothing was replaced")
            .fix("try again when it is done"));
    };
    room(
        &shelf,
        old.saturating_add(new),
        "make room on that disk, then doze restore",
    )?;
    if !agreed(ctx, mode, &wanted, (a, cfg))? {
        return Ok(Done::ok(View::Restored(Restored::default())));
    }
    let changed = shared_settings::change(ctx, mode, notices, cfg, (&mut wanted, a))?;
    say(ctx, mode, &wanted.blocks.sleeps_said("replaced"));
    let undid = wanted.from.path().file_name().filter(|_| a.undo);
    let undid = undid.map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let restored = place::place(
        ctx,
        mode,
        wanted,
        Copy {
            to: To::Shelf(shelf),
            before: true,
            undid,
        },
    )
    .map_err(|d| shared_settings::not_followed(d, &changed))?;
    Ok(Done::ok(View::Restored(restored)))
}

/// `db: 48 MB in place of 52 MB`.
fn replaces(w: &Wanted, b: &backup::Block) -> String {
    let new = w.of(&b.name).map_or(0, manifest::Block::bytes);
    let there = b.parts().next().is_some();
    let new = if new == 0 {
        "nothing, as it was then".into()
    } else {
        size(new)
    };
    if w.lost {
        return format!(
            "{new} in place of what the stopped restore left; its old data is given up"
        );
    }
    match there {
        true => format!("{new} in place of the {} it has now", size(b.bytes())),
        false => format!("{new}; it has no data now"),
    }
}

/// The command as it was typed.
fn typed(a: &Restore) -> String {
    typed_with(a, a.change_shared)
}

fn typed_with(a: &Restore, change_shared: bool) -> String {
    let mut with = String::from("doze restore");
    if a.undo {
        with.push_str(" --undo");
    }
    if let Some(from) = &a.from {
        with.push_str(&format!(" --from {}", shown(from)));
    }
    for (flag, given) in [
        ("--shared", a.shared),
        ("--change-shared", change_shared),
        ("--any-version", a.any_version),
    ] {
        if given {
            with.push(' ');
            with.push_str(flag);
        }
    }
    for n in &a.names {
        with.push(' ');
        with.push_str(n);
    }
    with
}

fn plan(w: &Wanted, a: &Restore, cfg: &Config) -> Plan {
    let mut plan = Plan::new(typed(a));
    for line in shared_settings::said(w, a, cfg) {
        plan.step("its settings", Op::Change, line, "before its data");
    }
    for b in &w.blocks.all {
        plan.step(&b.name, Op::Change, "its data", replaces(w, b));
    }
    for s in w.blocks.sleeps() {
        plan.step(&s, Op::Do, "sleep, and wake after it", "");
    }
    for (b, others) in w.of_others() {
        let whose = format!("{} is theirs too", b.shared);
        plan.step(
            &b.name,
            Op::Change,
            format!("the data of {}", listed(&others)),
            whose,
        );
    }
    for n in &w.notes {
        plan.step("left as it is", Op::Do, n.clone(), "");
    }
    plan
}

/// The lines before the question.
fn said(ctx: &Ctx<'_>, w: &Wanted, (a, cfg): (&Restore, &Config)) -> Vec<String> {
    let m: &Manifest = &w.from.manifest;
    let of = w.elses().map(|of| format!(", {of}")).unwrap_or_default();
    let mut out = vec![format!(
        "from {}, taken {}{of}",
        shown(w.from.path()),
        taken_ago(ctx, m)
    )];
    for b in &w.blocks.all {
        out.push(format!("{}: {}", b.name, replaces(w, b)));
    }
    for (b, others) in w.of_others() {
        out.push(format!(
            "{} is the shared container {}: this replaces the data of {} too",
            b.name,
            b.shared,
            listed(&others)
        ));
    }
    out.extend(shared_settings::said(w, a, cfg));
    out.extend(w.notes.iter().cloned());
    out
}

/// Asks on a terminal; refuses (exit 9) where nobody can answer. With nothing there to replace there is no question.
fn agreed(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    w: &Wanted,
    (a, cfg): (&Restore, &Config),
) -> Result<bool, Diagnostic> {
    let others = w.of_others();
    let empty = !w.lost && w.blocks.all.iter().all(|b| b.parts().next().is_none());
    if (mode.yes || empty) && (others.is_empty() || a.shared) {
        return Ok(true);
    }
    let lines = said(ctx, w, (a, cfg));
    if ctx.interactive() && !mode.json {
        for l in &lines {
            let _ = writeln!(ctx.err, "{l}");
        }
        let back = match w.lost {
            true => "there is no way back to what was there before that restore",
            false if a.undo => "what is there now is kept in a file of its own",
            false => "what is there now is kept: doze restore --undo brings it back",
        };
        let _ = writeln!(ctx.err, "{back}");
        let _ = write!(
            ctx.err,
            "Replace the data of {}? [y/N] ",
            listed(&w.names())
        );
        let _ = ctx.err.flush();
        if let Some(yes) = ctx.host.ask_or(w.blocks.ask.interrupt()) {
            return Ok(yes);
        }
    }
    let mut way = format!("{} -y", typed(a));
    if !others.is_empty() && !a.shared {
        way.push_str(" --shared");
    }
    let d = Diagnostic::new(ids::NEEDS_YES, "restore replaces data and will not guess");
    let d = lines.into_iter().fold(d, Diagnostic::note);
    Err(d.fix(format!("{way} · --dry-run shows what goes")))
}

/// What a restore did. No blocks: nothing.
#[derive(Debug, Default, Serialize)]
pub struct Restored {
    pub(crate) blocks: Vec<String>,
    pub(crate) from: PathBuf,
    /// Where the data is that was there before; empty: there is none.
    pub(crate) kept: PathBuf,
    /// How many files hold what restores of this project replaced, and their bytes: they stay until a person deletes them.
    pub(crate) kept_files: usize,
    pub(crate) kept_bytes: u64,
    /// It was an undo.
    #[serde(skip)]
    pub(crate) undid: bool,
    /// What is not as the backup has it, each a sentence.
    pub(crate) notes: Vec<String>,
    pub(crate) awake_again: Vec<String>,
    pub(crate) away_ms: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) trouble: String,
    /// What was there before a restore that was stopped halfway is there again, and nothing else was done.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) half_done_undone: bool,
}

impl Restored {
    pub(crate) fn human(&self, p: Paint) -> String {
        if self.blocks.is_empty() {
            return format!("{}\n", p.dim("nothing was replaced"));
        }
        let names = listed(&self.blocks);
        if self.half_done_undone {
            let ok = p.ok("✓");
            return format!("{ok} {names} as before the restore that was stopped halfway\n");
        }
        let mut out = format!(
            "{} {names} restored from {}\n",
            p.ok("✓"),
            shown(&self.from)
        );
        for n in &self.notes {
            out.push_str(&format!("  {}\n", p.dim(n)));
        }
        out.push_str(&again(&self.awake_again, self.away_ms, &self.trouble, p));
        if !self.kept.as_os_str().is_empty() {
            let kept = shown(&self.kept);
            out.push_str(&format!("  what was there before is in {kept}\n"));
            match self.undid {
                true => out.push_str(&format!(
                    "  the way back: doze restore --from {kept}; one more --undo undoes the restore before\n"
                )),
                false => out.push_str("  the way back: doze restore --undo\n"),
            }
            let room = kept_said(self.kept_files, self.kept_bytes);
            out.push_str(&format!("  {}\n", p.dim(&room)));
        }
        out
    }
}

/// How much room what restores replaced takes.
pub(crate) fn kept_said(files: usize, bytes: u64) -> String {
    let (what, them) = match files {
        1 => ("1 file holds".to_owned(), "it"),
        n => (format!("{n} files hold"), "them"),
    };
    format!(
        "{what} what restores replaced, {}: doze never deletes {them} by itself",
        size(bytes)
    )
}
