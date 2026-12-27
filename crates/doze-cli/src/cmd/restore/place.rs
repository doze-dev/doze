//! The new data in place of the old, with the blocks held still. Until [`note::Held::placed`] the old data is the
//! truth, and every way out before it puts all of it back.

use super::{Restored, Wanted};
use crate::cmd::ask::Stop;
use crate::cmd::backup::{Copy, Held, copied, hold, interrupted, say, stamp};
use crate::ctx::Ctx;
use crate::diag::{Diagnostic, ids};
use crate::output::Mode;
use doze_backup::note::{self, Note};
use doze_backup::replace::replace;
use doze_backup::{Engine, Place, Spot, shelf};
use doze_control::{Op, Request};
use doze_daemon::container::{FirstStart, VOLUME_LABEL, new_id};
use doze_order::Order;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

pub(super) fn place(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    mut w: Wanted,
    kept: Copy,
) -> Result<Restored, Diagnostic> {
    let held = hold(&w.blocks, true)?;
    let done = fresh(&mut w, mode).and_then(|()| {
        let old = if w.lost {
            None
        } else {
            if w.blocks.bytes() > 0 {
                say(ctx, mode, "what is there now is kept first:");
            }
            Some(copied::into(ctx, mode, &w.blocks, &held, &kept)?.1)
        };
        // When this fails, the old data is back, and the file it was in is gone; or the note says that it is needed.
        replaced(ctx, mode, &mut w, &held, old.as_deref())?;
        // It is the way back by now, and is named so.
        let old = old.map(|old| shelf::kept_at(&old).unwrap_or(old));
        Ok(old)
    });
    copied::interrupted_said(ctx, mode, &w.blocks);
    let back = held.release();
    let old = done.map_err(|d| match back.trouble.is_empty() {
        true => d,
        false => d.note(back.trouble.clone()),
    })?;
    let all = shelf::all(&ctx.home, &w.blocks.stack).unwrap_or_default();
    let (kept_files, kept_bytes) = shelf::replaced(&all, &w.blocks.project);
    let of = w.elses().map(|of| format!("the backup is {of}"));
    w.notes.extend(of);
    Ok(Restored {
        blocks: w.names(),
        from: w.from.path().to_owned(),
        kept: old.unwrap_or_default(),
        kept_files,
        kept_bytes,
        undid: !kept.undid.is_empty(),
        notes: w.notes,
        awake_again: back.awake,
        away_ms: u64::try_from(back.away.as_millis()).unwrap_or(u64::MAX),
        trouble: back.trouble,
        half_done_undone: false,
    })
}

/// The blocks as they are now that they are held (`copied::same`). What is half replaced is that still, or a daemon has put
/// the old data back meanwhile, and then it is not given up unasked.
fn fresh(w: &mut Wanted, mode: &Mode) -> Result<(), Diagnostic> {
    if !w.lost {
        return copied::same(&mut w.blocks, mode, true);
    }
    let now = w.blocks.again(mode)?;
    for (was, is) in w.blocks.all.iter_mut().zip(now) {
        if is.data.half_restored.is_empty() || !is.is_still(was) {
            let what = format!("the data of {} changed hands a moment ago", was.name);
            return Err(Diagnostic::new(ids::DAEMON_REFUSED, what)
                .note(is.data.refused)
                .fix("run it again"));
        }
        *was = is;
    }
    Ok(())
}

fn replaced(
    ctx: &mut Ctx<'_>,
    mode: &Mode,
    w: &mut Wanted,
    held: &Held,
    kept: Option<&Path>,
) -> Result<(), Diagnostic> {
    let engine = Engine::of(&ctx.home);
    let old = spots(w);
    let new = renewed(&old)?;
    let note = Note {
        project: w.blocks.project.clone(),
        stack: w.blocks.stack.clone(),
        kept: kept.map(Path::to_owned),
        spots: old,
        ..Note::default()
    };
    let refused = |why: String| Diagnostic::new(ids::DAEMON_REFUSED, why);
    let when = stamp(ctx);
    let mut begun = note::Held::begin(&ctx.home, &when, note).map_err(|why| {
        // Nothing was touched: the copy of what is there is of no use.
        if let Some(kept) = kept {
            let _ = std::fs::remove_file(kept);
        }
        refused(why)
    })?;
    if w.lost {
        // From here on the older note is not needed to say that this is half replaced.
        begun = begun.takes_over().map_err(refused)?;
    }
    say(ctx, mode, "putting the backup's data in place…");
    let stop = || w.blocks.ask.raised() || held.lost();
    let put = replace(&engine, &w.from, &new, &stop).map_err(|e| {
        if w.blocks.ask.raised() {
            return interrupted();
        }
        if held.lost() {
            return refused(
                "doze's daemon was stopped, so it keeps nothing still any longer".into(),
            );
        }
        refused(format!("the data was not replaced: {e}"))
    });
    let tasks = tasks(w, &new);
    let why = match put {
        Ok(links) => match begun.placed(tasks) {
            Ok(()) => {
                let out = links.iter().map(|l| format!("left out: {l}"));
                w.notes.extend(out);
                after(w, &new);
                return Ok(());
            }
            Err(why) => refused(why),
        },
        Err(why) => why,
    };
    let Some(kept) = kept else {
        return Err(why
            .note("what is there now is half replaced, and there is no older data to go back to")
            .fix("the same command again, once that is mended"));
    };
    say(ctx, mode, "putting the old data back…");
    match begun.put_back(&engine) {
        Ok(()) => Err(why.note("the old data is back, and nothing was changed")),
        Err(e) => Err(why
            .note(format!("the old data could not be put back: {e}"))
            .note(format!("it is whole in {}", doze_os::fs::shown(kept)))
            .fix("doze restore --undo, once that is mended")),
    }
}

/// The places of the parts the backup has, as they are now.
fn spots(w: &Wanted) -> Vec<Spot> {
    let mut all = Vec::new();
    for b in &w.blocks.all {
        let parts = w
            .of(&b.name)
            .map(|m| m.parts.as_slice())
            .unwrap_or_default();
        all.extend(parts.iter().filter_map(|p| b.spot(&p.name)));
    }
    all
}

/// The same with a new word on each volume: it holds other data, and whoever knew the old sees that.
fn renewed(old: &[Spot]) -> Result<Vec<Spot>, Diagnostic> {
    let mut new = old.to_vec();
    for s in &mut new {
        if let Place::Volume { labels, .. } = &mut s.place {
            let id = new_id().map_err(|why| Diagnostic::new(ids::HOME_UNUSABLE, why))?;
            labels.insert(VOLUME_LABEL.to_owned(), id);
        }
    }
    Ok(new)
}

fn id_of(s: &Spot) -> Option<(&str, &str)> {
    match &s.place {
        Place::Volume { name, labels, .. } => Some((name, labels.get(VOLUME_LABEL)?)),
        Place::Folder(_) => None,
    }
}

/// How each task that works on these last ran on the data that is there now. One that is not in the backup did not.
fn tasks(w: &Wanted, new: &[Spot]) -> BTreeMap<String, Value> {
    let mut out: BTreeMap<String, Value> = BTreeMap::new();
    for b in &w.blocks.all {
        let then = w.of(&b.name).map(|m| &m.tasks);
        for task in b.data.tasks.keys() {
            let rec = then
                .and_then(|t| t.get(task))
                .cloned()
                .unwrap_or(Value::Null);
            // One that works on two of them is told what each has now.
            let rec = match out.remove(task) {
                Some(Value::Null) => Value::Null,
                Some(_) if rec.is_null() => Value::Null,
                Some(before) => before,
                None => rec,
            };
            out.insert(task.clone(), on_new(rec, b, new));
        }
    }
    out
}

/// `rec` with the word of the data `b` has now. Only that of a shared container is written there.
fn on_new(mut rec: Value, b: &crate::cmd::backup::Block, new: &[Spot]) -> Value {
    let Some(rec_of) = rec.as_object_mut() else {
        return rec;
    };
    let data = rec_of
        .entry("data")
        .or_insert_with(|| Value::Object(serde_json::Map::new()));
    let Some(data) = data.as_object_mut() else {
        return rec;
    };
    if b.shared.is_empty() {
        data.remove(&b.name);
        return rec;
    }
    let mut ids: Vec<&str> = Vec::new();
    for v in &b.data.volumes {
        let its = new
            .iter()
            .filter_map(id_of)
            .find(|(name, _)| *name == v.volume);
        let stays = v.labels.get(VOLUME_LABEL).map(String::as_str);
        ids.extend(its.map(|(_, id)| id).or(stays));
    }
    // As the shared container's daemon says it (`container::engine::data_of`).
    ids.order();
    data.insert(b.name.clone(), Value::String(ids.join("+")));
    rec
}

/// Once the new data is in place: what doze notes of it. None of it undoes the restore when it fails.
fn after(w: &mut Wanted, new: &[Spot]) {
    for b in w.blocks.all.iter().filter(|b| !b.is_folder()) {
        let its = new.iter().filter(|s| s.block == b.name);
        let volumes: Vec<(&str, &str, &str)> = its
            .filter_map(|s| id_of(s).map(|(name, id)| (s.part.as_str(), name, id)))
            .collect();
        let none = Value::Null;
        let noted = w
            .from
            .manifest
            .block(&b.name)
            .map_or(&none, |m| &m.first_start);
        let note = FirstStart::in_folder(Path::new(&b.data.folder)).restored(&volumes, noted);
        if let Err(why) = note {
            w.notes.push(format!("{}: {why}", b.name));
        }
    }
    let heard = w.blocks.ask.call_while(
        Request::op(Op::Restored),
        std::time::Duration::from_secs(60),
        &mut || {},
    );
    // The daemon looks again when what is held is let go of, and when it starts, and until then the tasks may run again.
    match heard {
        Err(Stop::Failed(e)) => w.notes.push(e.to_string()),
        Err(Stop::Interrupted) | Ok(_) => {}
    }
}
