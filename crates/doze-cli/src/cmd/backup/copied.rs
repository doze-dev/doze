//! The data of some blocks into a file, with them held still: what `doze backup` does, and `doze restore` with what it
//! is about to replace.

use super::blocks::{Block, Blocks, interrupted};
use super::{Copied, Held, Line, begun, hold, is_there, say, size, stamp};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::Mode;
use doze_backup::manifest::{self, FORMAT, Manifest, Part};
use doze_backup::written::Written;
use doze_backup::{Engine, STOPPED, Spot, shelf};
use doze_daemon::container::FirstStart;
use std::path::{Path, PathBuf};

/// Where it goes. The name in a folder is made once the blocks are held, from the time then.
pub(crate) enum To {
    File(PathBuf),
    /// The project's shelf.
    Shelf(PathBuf),
    /// Another folder, and what the name begins with.
    Folder(PathBuf, String),
}

impl To {
    pub(crate) fn folder(&self) -> &Path {
        match self {
            To::File(at) => at.parent().unwrap_or(at),
            To::Shelf(dir) | To::Folder(dir, _) => dir,
        }
    }

    fn begin(&self, stamp: &str, before: bool) -> std::io::Result<Written> {
        match self {
            To::File(at) => Written::begin(at),
            To::Shelf(dir) if before => shelf::begin_before(dir, stamp),
            To::Shelf(dir) => shelf::begin(dir, "", stamp),
            To::Folder(dir, first) => shelf::begin(dir, first, stamp),
        }
    }
}

/// Which file it goes into.
pub(crate) struct Copy {
    pub(crate) to: To,
    /// It is what a restore replaces: a part that is not there is written down too, as nothing.
    pub(crate) before: bool,
    /// That restore is an undo: the name of the file it puts back.
    pub(crate) undid: String,
}

/// Stops the blocks, copies them and has them woken again, whatever comes of it.
pub(crate) fn copy(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    mut blocks: Blocks,
    copy: Copy,
) -> Result<Copied, Diagnostic> {
    let _begun = begun(ctx)?;
    let held = hold(&blocks, false)?;
    let written = same(&mut blocks, mode, false);
    let written = written.and_then(|()| into(ctx, mode, &blocks, &held, &copy));
    interrupted_said(ctx, mode, &blocks);
    let mut notes = held.notes.clone();
    let back = held.release();
    let half = blocks.all.iter().filter(|b| !b.data.unfinished.is_empty());
    notes.extend(half.map(|b| {
        let how = &b.data.unfinished;
        format!("{how}. This is a copy of what it left, and a restore puts it back as that")
    }));
    let whole = blocks.all.iter().filter(|b| b.data.unfinished.is_empty());
    notes.extend(whole.filter_map(Block::unknown_writer));
    let (manifest, file) = written.map_err(|d| match back.trouble.is_empty() {
        true => d,
        false => d.note(back.trouble.clone()),
    })?;
    Ok(Copied {
        stored: std::fs::metadata(&file).map_or(0, |m| m.len()),
        bytes: manifest.bytes(),
        blocks: manifest
            .blocks
            .iter()
            .map(|b| Line {
                name: b.name.clone(),
                kind: b.kind.clone(),
                bytes: b.bytes(),
            })
            .collect(),
        left_out: manifest.left_out,
        unfinished: blocks.unfinished.iter().map(|l| l.block.clone()).collect(),
        notes,
        file,
        elsewhere: false,
        awake_again: back.awake,
        away_ms: u64::try_from(back.away.as_millis()).unwrap_or(u64::MAX),
        trouble: back.trouble,
    })
}

/// Ctrl-C was heard, though what slept has to be woken before this ends, which may take a while.
pub(crate) fn interrupted_said(ctx: &mut Ctx<'_>, mode: &Mode, blocks: &Blocks) {
    if blocks.ask.raised() {
        let line = "interrupted: waking what slept (Ctrl-C again leaves that to doze's daemon)";
        say(ctx, mode, line);
    }
}

/// The blocks as they are now that they are held: nobody writes to them any more, and what was looked at before anybody was
/// asked may have changed since. What is there now is refused when it is not what the person agreed to.
pub(crate) fn same(blocks: &mut Blocks, mode: &Mode, replaces: bool) -> Result<(), Diagnostic> {
    let now = blocks.again(mode)?;
    still(&mut blocks.all, now, &blocks.project, replaces)
}

fn still(
    all: &mut [Block],
    now: Vec<Block>,
    project: &Path,
    replaces: bool,
) -> Result<(), Diagnostic> {
    for (was, mut is) in all.iter_mut().zip(now) {
        let why = [&is.data.refused, &is.data.half_restored]
            .into_iter()
            .find(|why| !why.is_empty())
            .cloned()
            .or_else(|| changed(was, &is, project, replaces));
        if let Some(why) = why {
            let what = format!("the data of {} changed hands a moment ago", was.name);
            let d = Diagnostic::new(ids::DAEMON_REFUSED, what).note(why);
            return Err(d.fix("run it again"));
        }
        // What only its container said, or only while it was awake.
        if is.data.digest.is_empty() {
            is.data.digest = std::mem::take(&mut was.data.digest);
        }
        is.data.sleeps = std::mem::take(&mut was.data.sleeps);
        *was = is;
    }
    Ok(())
}

/// What is not as the person was told.
fn changed(was: &Block, is: &Block, project: &Path, replaces: bool) -> Option<String> {
    if !is.is_still(was) {
        return Some("it is another one, or something else runs on it".into());
    }
    let knows =
        |dir: &str| Path::new(dir) == project || was.data.used_by.iter().any(|p| p.dir == dir);
    if let Some(p) = is.data.used_by.iter().find(|p| !knows(&p.dir)) {
        return Some(format!("the project {} uses it now too", p.name));
    }
    let was_there = |name: &str| was.parts().any(|(p, _)| p.name == name);
    let mut there = is.parts().map(|(p, _)| p.name);
    let new = there.find(|name| replaces && !was_there(name))?;
    Some(format!("there is data in {new} now, and there was none"))
}

/// Writes the file.
pub(crate) fn into(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    blocks: &Blocks,
    held: &Held,
    copy: &Copy,
) -> Result<(Manifest, PathBuf), Diagnostic> {
    let engine = Engine::of(&ctx.home);
    let failed = |what: &str, e: &std::io::Error| match e.to_string() {
        why if why != STOPPED => {
            Diagnostic::new(ids::DAEMON_REFUSED, format!("{what} was not copied: {why}"))
                .note("no file was kept")
        }
        _ if !blocks.ask.raised() => {
            let why = "doze's daemon keeps it still no longer (it was stopped, or this command was for minutes): no file was kept";
            Diagnostic::new(ids::DAEMON_REFUSED, why).fix("run it again")
        }
        _ => interrupted().note("no file was kept"),
    };
    let stop = || blocks.ask.raised() || held.lost();
    let mut to =
        copy.to
            .begin(&stamp(ctx), copy.before)
            .map_err(|e| match (&copy.to, e.kind()) {
                (To::File(at), std::io::ErrorKind::AlreadyExists) => is_there(at),
                _ => failed("the data", &e),
            })?;
    let file = to.path().to_owned();
    let mut done = Vec::new();
    for b in &blocks.all {
        let mut entry = entry(b, copy.before);
        if entry.parts.is_empty() {
            continue;
        }
        if b.parts().next().is_some() {
            say(
                ctx,
                mode,
                &format!("copying {} ({})…", b.name, size(b.bytes())),
            );
        }
        let there = b.parts().filter_map(|(p, _)| b.spot(p.name));
        let spots: Vec<Spot> = there.collect();
        doze_backup::copy::block(&engine, &mut to, &mut entry, &spots, &stop)
            .map_err(|e| failed(&b.name, &e))?;
        // The files' own size, as it is said everywhere, and not that of a tar of them.
        for (p, bytes) in b.parts() {
            let its = entry.parts.iter_mut().filter(|e| e.name == p.name);
            its.for_each(|e| e.bytes = bytes);
        }
        done.push(entry);
    }
    let taken = doze_control::Timestamp::from_system_time(ctx.host.now());
    let manifest = Manifest {
        format: FORMAT,
        doze: ctx.host.version().to_owned(),
        project: blocks.stack.clone(),
        folder: Manifest::word_of(&blocks.project),
        taken: taken.as_str().to_owned(),
        platform: crate::platform::os_arch(),
        before_restore: copy.before,
        undid: copy.undid.clone(),
        blocks: done,
        left_out: blocks.left_out(),
    };
    // The last look: up to here somebody may have begun to write. A command that was stopped where it stands (Ctrl-Z) for
    // minutes held nothing meanwhile, and may not have heard of it yet, so each daemon has to say that it still holds.
    if blocks.ask.raised() || !held.holds() {
        return Err(failed("the data", &std::io::Error::other(STOPPED)));
    }
    to.finish(&manifest).map_err(|e| failed("the data", &e))?;
    Ok((manifest, file))
}

/// What the manifest says of `b`; `before`: of what is not there too.
fn entry(b: &Block, before: bool) -> manifest::Block {
    let part = |name: &str, path: &str, volume: bool| Part {
        name: name.to_owned(),
        kind: if volume { "volume" } else { "folder" }.to_owned(),
        path: path.to_owned(),
        ..Part::default()
    };
    let parts = if !before {
        let there = b.parts().map(|(p, _)| part(p.name, p.path, p.volume));
        there.collect()
    } else if b.is_folder() {
        vec![part(super::blocks::FOLDER, "", false)]
    } else {
        let all = b.data.volumes.iter();
        all.map(|v| part(&v.name, &v.path, true)).collect()
    };
    let volumes = b.data.volumes.iter().filter(|v| v.there);
    let volumes: Vec<(&str, &str)> = volumes
        .map(|v| (v.name.as_str(), v.volume.as_str()))
        .collect();
    let first = FirstStart::in_folder(Path::new(&b.data.folder)).of_copies(&volumes);
    let (image, digest) = b.written_by().unwrap_or_default();
    manifest::Block {
        name: b.name.clone(),
        kind: b.data.kind.clone(),
        image,
        digest,
        module: b.data.module.clone(),
        version: b.data.version.clone(),
        shared: b.shared.clone(),
        used_by: b.data.used_by.iter().map(|p| p.name.clone()).collect(),
        parts,
        tasks: b.data.tasks.clone(),
        first_start: first,
        unfinished: b.data.unfinished.clone(),
    }
}

#[cfg(test)]
#[path = "copied_tests.rs"]
mod tests;
