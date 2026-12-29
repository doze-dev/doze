//! `doze backup [block…]`: the data of the project's blocks in one file. What is copied is stopped while it is, with
//! what uses it, by the daemons that run it (`held.rs`); that is said before, and what is awake again after.

mod blocks;
pub(crate) mod copied;
mod held;
mod list;

pub(crate) use blocks::{
    Block, Blocks, FOLDER, folder_of, gather, half_restored, interrupted, refused,
};
use copied::copy;
pub(crate) use copied::{Copy, To};
pub(crate) use held::{Held, hold};
pub(crate) use list::Listing;

use crate::cli::data::Backup;
use crate::cmd::task::since;
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::{Done, Mode, Outcome};
use crate::paint::Paint;
use crate::plan::{Op, Plan};
use crate::stack;
use crate::view::View;
use doze_backup::manifest::Manifest;
use doze_backup::shelf;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Said of every backup that is written.
const SECRETS: &str = "it may hold passwords and people's data: only you can read it";

pub(crate) fn run(ctx: &mut Ctx<'_>, mode: &Mode, a: &Backup) -> Outcome {
    if a.list {
        return list::list(ctx, mode);
    }
    let mut blocks = gather(ctx, mode, &a.names, "doze backup")?;
    if a.names.is_empty() {
        blocks.without_unfinished();
    } else if let Some(b) = blocks.all.iter().find(|b| b.data.sets_up) {
        return Err(sets_up(&b.name));
    }
    if let Some(b) = blocks.all.iter().find(|b| !b.data.half_restored.is_empty()) {
        return Err(half_restored(b).note("nothing was stopped or copied"));
    }
    if let Some(b) = blocks.all.iter().find(|b| !b.data.refused.is_empty()) {
        return Err(Diagnostic::new(
            ids::DAEMON_REFUSED,
            format!("{} cannot be copied now, and nothing was stopped", b.name),
        )
        .note(b.data.refused.clone())
        .fix("doze backup <name…> copies the others"));
    }
    if blocks.all.iter().all(|b| b.parts().next().is_none()) {
        let none = match blocks.unfinished.is_empty() {
            true => "there is no data to copy yet",
            false => {
                "nothing was copied: all the data there is, is of a first start that is not finished"
            }
        };
        let mut none = Diagnostic::new(ids::NOTHING_TO_DO, none);
        if !blocks.unfinished.is_empty() {
            none = none.fix("doze status shows how far each is");
        }
        let left = blocks.left_out();
        let said = left.iter().map(|l| format!("{}: {}", l.block, l.why));
        return Err(said.fold(none, Diagnostic::note));
    }
    if a.dry.dry_run {
        return Ok(Done::ok(View::Plan(plan(&blocks, a))));
    }
    let to = place(ctx, &blocks, a.to.as_deref())?;
    room(
        to.folder(),
        blocks.bytes(),
        "--to a file or folder on another disk",
    )?;
    say(ctx, mode, &blocks.sleeps_said("copied"));
    let mut copied = copy(
        ctx,
        mode,
        blocks,
        Copy {
            to,
            before: false,
            undid: String::new(),
        },
    )?;
    copied.elsewhere = a.to.is_some();
    let problem = not_all(&copied);
    Ok(Done {
        view: View::Backup(copied),
        problem,
    })
}

fn sets_up(name: &str) -> Diagnostic {
    Diagnostic::new(
        ids::DAEMON_REFUSED,
        format!("{name} has not finished its first start: wait for it, or leave it out"),
    )
    .note("a copy would stop it in the middle, and nothing was stopped")
    .fix(format!(
        "doze logs -f {name} shows how far it is; once it is ready, or its time to start is over and its port is open, it can be copied"
    ))
}

/// A file was written, and there is data of the project that is not in it.
fn not_all(copied: &Copied) -> Option<Diagnostic> {
    let first = copied.unfinished.first()?;
    let names = stack::unique(&copied.unfinished);
    let what = format!(
        "not all was copied: {} is not in the backup",
        listed(&names)
    );
    Some(
        Diagnostic::new(ids::DAEMON_REFUSED, what)
            .note("the backup that was written is good: it has all the others")
            .note("the first start of a container has to be finished before its data is whole")
            .fix(format!("doze why {first}")),
    )
}

/// Held until the copy is done, wherever it goes: nobody takes doze or its data away meanwhile.
pub(crate) fn begun(ctx: &Ctx<'_>) -> Result<doze_os::fs::Lock, Diagnostic> {
    use doze_os::copying;
    let nothing = "nothing was stopped, copied or replaced";
    match copying::begin(&ctx.home) {
        Ok(Some(held)) => Ok(held),
        Ok(None) => {
            let why = "doze, or its containers engine, is being uninstalled";
            Err(Diagnostic::new(ids::DAEMON_REFUSED, why).note(nothing))
        }
        Err(e) => {
            let at = shown(&ctx.home.join("locks"));
            Err(Diagnostic::new(ids::HOME_UNUSABLE, format!("{at}: {e}")).note(nothing))
        }
    }
}

/// A line of what goes on, for a person who waits.
pub(crate) fn say(ctx: &mut Ctx<'_>, mode: &Mode, line: &str) {
    if !mode.json && !mode.quiet && !line.is_empty() {
        let _ = writeln!(ctx.err, "{line}");
        let _ = ctx.err.flush();
    }
}

fn plan(blocks: &Blocks, a: &Backup) -> Plan {
    let mut with = String::from("doze backup");
    for n in &a.names {
        with.push(' ');
        with.push_str(n);
    }
    let mut plan = Plan::new(with);
    for b in &blocks.all {
        for (part, bytes) in b.parts() {
            plan.step(&b.name, Op::Add, part.kind_said(), size(bytes));
        }
    }
    for s in blocks.sleeps() {
        plan.step(&s, Op::Do, "sleep, and wake after the copy", "");
    }
    for l in blocks.left_out() {
        plan.step(&l.block, Op::Do, format!("leave out {}", l.what), l.why);
    }
    plan
}

/// Where the file goes: on the project's shelf, or in the folder or under the name given.
fn place(ctx: &Ctx<'_>, blocks: &Blocks, to: Option<&Path>) -> Result<To, Diagnostic> {
    let failed = |at: &Path, e: std::io::Error| {
        Diagnostic::new(ids::HOME_UNUSABLE, format!("{}: {e}", at.display()))
    };
    let Some(to) = to else {
        let dir = shelf::made(&ctx.home, &blocks.stack);
        let dir = dir.map_err(|e| failed(&shelf::folder(&ctx.home, &blocks.stack), e))?;
        return Ok(To::Shelf(dir));
    };
    let to = ctx.cwd.join(to);
    if to.is_dir() {
        return Ok(To::Folder(to, format!("{}-", blocks.stack)));
    }
    if to.exists() {
        return Err(is_there(&to));
    }
    if to.extension().is_none_or(|x| x != "tar") {
        let what = format!(
            "{} is neither a folder nor a name that ends in .tar",
            to.display()
        );
        return Err(Diagnostic::new(ids::USAGE, what).fix("--to ~/copy.tar"));
    }
    match to.parent() {
        Some(dir) if !dir.is_dir() => Err(Diagnostic::new(
            ids::HOME_UNUSABLE,
            format!("there is no folder {}", dir.display()),
        )),
        _ => Ok(To::File(to)),
    }
}

pub(crate) fn is_there(to: &Path) -> Diagnostic {
    Diagnostic::new(
        ids::CONFIG_EXISTS,
        format!("{} is there already, and nothing was written", shown(to)),
    )
    .fix("--to another name, or delete it first")
}

/// Now, as a file is named by it: in this machine's zone.
pub(crate) fn stamp(ctx: &Ctx<'_>) -> String {
    let now = doze_control::Timestamp::from_system_time(ctx.host.now());
    crate::clock::stamp(&now, &crate::clock::zone(ctx.host.var("TZ").as_deref()))
}

/// Refuses when the disk of the folder `dir` has less than `needs` bytes free. What it is a copy of is not known to
/// shrink.
pub(crate) fn room(dir: &Path, needs: u64, way: &str) -> Result<(), Diagnostic> {
    use doze_fs::fs::Fs;
    let Ok(Some(space)) = doze_fs::fs::RealFs.space(dir) else {
        return Ok(());
    };
    if space.free > needs {
        return Ok(());
    }
    Err(Diagnostic::new(
        ids::DAEMON_REFUSED,
        format!(
            "it may need {}, and the disk with {} has {} free: nothing was stopped or written",
            size(needs),
            dir.display(),
            size(space.free)
        ),
    )
    .fix(way))
}

pub(crate) fn size(bytes: u64) -> String {
    doze_display::size(i64::try_from(bytes).unwrap_or(i64::MAX))
}

/// `db, cache and kafka`.
pub(crate) fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [all @ .., last] => format!("{} and {last}", all.join(", ")),
    }
}

/// `path` with the person's own folder as `~`.
pub(crate) fn shown(path: &Path) -> String {
    let path = doze_os::fs::shown(path);
    doze_display::tilde(&path, doze_display::home().as_deref()).into_owned()
}

/// How long ago a backup was taken, for a sentence; nothing for a time that does not read.
pub(crate) fn taken_ago(ctx: &Ctx<'_>, m: &Manifest) -> String {
    match doze_control::Timestamp::parse(&m.taken).and_then(|t| t.to_system_time()) {
        Some(at) => format!("{} ago", since(Some(at), ctx.host.now())),
        None => "at an unknown time".into(),
    }
}

/// A backup that was written.
#[derive(Debug, Serialize)]
pub struct Copied {
    pub(crate) file: PathBuf,
    /// Not where a restore looks by itself.
    #[serde(skip)]
    pub(crate) elsewhere: bool,
    /// Its size, and that of the data in it.
    pub(crate) stored: u64,
    pub(crate) bytes: u64,
    pub(crate) blocks: Vec<Line>,
    pub(crate) left_out: Vec<doze_backup::manifest::LeftOut>,
    /// The blocks that are not in it, for their first start is not finished.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) unfinished: Vec<String>,
    /// What a restore of it will have to do without, each a sentence.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) notes: Vec<String>,
    /// What was stopped and is awake again, and for how long it was not.
    pub(crate) awake_again: Vec<String>,
    pub(crate) away_ms: u64,
    /// What did not wake, and why.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) trouble: String,
}

/// One block in it.
#[derive(Debug, Serialize)]
pub(crate) struct Line {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) bytes: u64,
}

impl Copied {
    pub(crate) fn human(&self, p: Paint) -> String {
        let names: Vec<String> = self.blocks.iter().map(|b| b.name.clone()).collect();
        let mut out = format!(
            "{} {} copied to {} ({})\n",
            p.ok("✓"),
            listed(&names),
            shown(&self.file),
            size(self.stored)
        );
        for l in &self.left_out {
            out.push_str(&format!(
                "  {}\n",
                p.dim(&format!("not in it: {} of {}: {}", l.what, l.block, l.why))
            ));
        }
        for n in &self.notes {
            out.push_str(&format!("  {} {n}\n", p.warn("!")));
        }
        out.push_str(&again(&self.awake_again, self.away_ms, &self.trouble, p));
        out.push_str(&format!("  {}\n", p.dim(SECRETS)));
        // The newest on the shelf is what a restore takes.
        let from = match self.elsewhere {
            true => format!(" --from {}", shown(&self.file)),
            false => String::new(),
        };
        out.push_str(&format!("  put it back: doze restore{from}\n"));
        out
    }
}

/// What is awake again.
pub(crate) fn again(awake: &[String], ms: u64, trouble: &str, p: Paint) -> String {
    let mut out = String::new();
    if !awake.is_empty() {
        let away = crate::cmd::report::round(Duration::from_millis(ms));
        let line = format!("awake again after {away}: {}", listed(awake));
        out.push_str(&format!("  {}\n", p.dim(&line)));
    }
    if !trouble.is_empty() {
        out.push_str(&format!("  {} {trouble}\n", p.warn("!")));
    }
    out
}
