//! Drawing a container's files on its details: the folder's path over its entries, or a file's path over its
//! text. A name too long for its column is cut in the middle and a line of text at the window's edge; nothing
//! wraps, and a narrow window gives up the time an entry was changed, then its size.

use crate::draw::Pen;
use crate::files::{Body, Files, Folder, Preview, Refusal};
use crate::model::Model;
use doze_containers_client::control::DirListing;
use doze_containers_view::Container;
use doze_containers_view::files::{self as said, NoText};
use doze_containers_view::format::bytes;
use doze_containers_view::text::middle;
use doze_containers_view::top::Key;
use doze_containers_view::top::files::{self as words, Showing};
use doze_containers_view::{Line, Tone};

/// The columns after the name, each with the gap before it: the size, and when it was changed.
const SIZE: usize = 11;
const MODIFIED: usize = 16;

/// The rows a file's text has in a body of `rows` under its path: one fewer when the text does not fit, for the
/// note of what is out of sight.
pub(crate) fn text_rows(lines: usize, rows: u16) -> usize {
    let room = usize::from(rows.saturating_sub(1));
    if lines > room {
        room.saturating_sub(1)
    } else {
        room
    }
}

/// The pane's keys, for what it shows now.
pub(crate) fn keys(m: &Model) -> Vec<Key> {
    let Some(f) = &m.files else {
        return Vec::new();
    };
    let asleep = |r: &Refusal| *r == Refusal::Asleep;
    let showing = match (&f.preview, &f.folder) {
        (Some(p), _) => match &p.body {
            Body::Refused(r) => Showing::Refused { asleep: asleep(r) },
            Body::NoText(NoText::NotAFile) | Body::Reading => Showing::File { saves: false },
            Body::Text(_) | Body::NoText(_) => Showing::File { saves: true },
        },
        (None, Folder::Refused(r)) => Showing::Refused { asleep: asleep(r) },
        (None, _) => Showing::Folder {
            opens: f
                .selected()
                .filter(|e| e.opens() || words::previews(e))
                .map(|e| e.opens()),
            root: f.at() == "/",
        },
    };
    words::legend(showing)
}

/// A refusal, as sentences: the wake offered for a sleeping engine, the update for an old one, else what was asked
/// and the engine's own words.
fn refused(m: &Model, c: &Container, path: &str, why: &Refusal, pen: &mut Pen<'_>) {
    let (first, second) = match why {
        Refusal::Asleep => said::asleep(&c.name),
        Refusal::TooOld => words::too_old(m.inv),
        Refusal::Said(why) => words::refused(path, why),
    };
    let tone = match why {
        Refusal::Said(_) => Tone::Bad,
        _ => Tone::Dim,
    };
    let room = usize::from(pen.area.width).saturating_sub(2);
    let mut lines = Line::of(first).wrap(room);
    lines.push(Line::new());
    // The engine's words are never cut: they wrap between words, and a word longer than a row goes on under itself.
    lines.extend(crate::draw_screens::whole(
        &Line::new().span(tone, second),
        room,
    ));
    for (n, line) in lines.iter().enumerate() {
        let y = 2 + u16::try_from(n).unwrap_or(u16::MAX - 2);
        pen.put(y, &Line::of(" ").then(line.clone()));
    }
}

/// The first row: the path, cut in the middle when it is long, and what stands at its right where there is room.
fn path_row(path: &str, right: &str, pen: &mut Pen<'_>) {
    let width = usize::from(pen.area.width);
    let shown = middle(path, width.saturating_sub(2));
    let line = Line::of(" ").bright(shown);
    pen.put(0, &line);
    pen.put_right(0, line.width(), Tone::Dim, right);
}

/// One entry: its name, then its size and when it was changed where the window has the room.
fn entry_row(e: &doze_containers_client::control::DirEntry, now_ms: u64, width: usize) -> Line {
    let (with_size, with_time) = (width >= 36, width >= 60);
    let after = usize::from(with_size) * SIZE + usize::from(with_time) * MODIFIED;
    let room = width.saturating_sub(3 + after).max(8);
    let name = middle(&words::name(e), room);
    let fill = room.saturating_sub(name.chars().count());
    let mut l = Line::of("   ")
        .span(words::tone(e), name)
        .text(" ".repeat(fill));
    if with_size {
        l = l.text(format!("{:>w$}", said::size(e), w = SIZE));
    }
    if with_time {
        l = l.dim(format!("  {}", said::modified(e, now_ms)));
    }
    l
}

/// The titles over the entries, each over its column.
fn titles(width: usize) -> Line {
    let [name, size, modified] = words::TITLES;
    let (with_size, with_time) = (width >= 36, width >= 60);
    let after = usize::from(with_size) * SIZE + usize::from(with_time) * MODIFIED;
    let room = width.saturating_sub(3 + after).max(8);
    let mut text = format!("   {name:<room$}");
    if with_size {
        text.push_str(&format!("{size:>w$}", w = SIZE));
    }
    if with_time {
        text.push_str(&format!("  {modified}"));
    }
    Line::new().dim(text.trim_end().to_owned())
}

/// A folder's entries under their titles, the selected one kept in sight; under them how many are out of sight,
/// and how many the engine did not list.
fn listing(m: &Model, f: &Files, l: &DirListing, pen: &mut Pen<'_>) {
    let width = usize::from(pen.area.width);
    if l.entries.is_empty() {
        pen.put(2, &Line::new().dim(format!(" {}", said::EMPTY)));
        return;
    }
    pen.put(1, &titles(width));
    let cut_short = words::more(l);
    let mut room = usize::from(pen.area.height.saturating_sub(2));
    room = room.saturating_sub(usize::from(cut_short.is_some()));
    if l.entries.len() > room {
        room = room.saturating_sub(1);
    }
    let first = (f.row + 1).saturating_sub(room);
    for (n, e) in l.entries.iter().enumerate().skip(first).take(room) {
        let y = 2 + u16::try_from(n - first).unwrap_or(u16::MAX - 2);
        let row = entry_row(e, m.now_ms, width);
        if n == f.row {
            pen.put_selected(y, &row);
        } else {
            pen.put(y, &row);
        }
    }
    let mut y = 2 + u16::try_from(room).unwrap_or(0);
    let below = l.entries.len().saturating_sub(first + room);
    let more = doze_containers_view::top::search::more(first, below);
    if !more.is_empty() {
        pen.put(y, &Line::new().dim(format!("   {more}")));
        y += 1;
    }
    if let Some(cut_short) = cut_short {
        pen.put(y, &Line::new().span(Tone::Warn, format!("   {cut_short}")));
    }
}

/// A file's text from line `down`, each line cut at the window's edge, with how much is above and below.
fn text(lines: &[String], down: usize, pen: &mut Pen<'_>) {
    let rows = text_rows(lines.len(), pen.area.height);
    let down = down.min(lines.len().saturating_sub(rows));
    let width = usize::from(pen.area.width).saturating_sub(1);
    for (n, line) in lines.iter().skip(down).take(rows).enumerate() {
        let y = 1 + u16::try_from(n).unwrap_or(u16::MAX - 1);
        pen.put(y, &Line::of(format!(" {line}")).cut(width));
    }
    let below = lines.len().saturating_sub(down + rows);
    if down + below > 0 {
        let more: Vec<String> = [(down, "above"), (below, "below")]
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, way)| format!("{n} {way}"))
            .collect();
        let note = format!(" … {} · j k scroll", more.join(", "));
        pen.put(1 + u16::try_from(rows).unwrap_or(0), &Line::new().dim(note));
    }
}

fn preview(m: &Model, c: &Container, p: &Preview, pen: &mut Pen<'_>) {
    let size = bytes(p.size);
    match &p.body {
        Body::Reading => {
            path_row(&p.path, words::READING, pen);
        }
        Body::Text(lines) => {
            path_row(&p.path, &size, pen);
            text(lines, p.down, pen);
        }
        Body::NoText(why) => {
            path_row(&p.path, "", pen);
            let name = said::base(&p.path);
            let room = usize::from(pen.area.width).saturating_sub(2);
            let lines = words::no_text(*why, &middle(name, room.saturating_sub(12)), p.size);
            let rows = lines.iter().flat_map(|l| l.wrap(room));
            for (n, line) in rows.enumerate() {
                let y = 2 + u16::try_from(n).unwrap_or(u16::MAX - 2);
                pen.put(y, &Line::of(" ").then(line));
            }
        }
        Body::Refused(why) => {
            path_row(&p.path, "", pen);
            refused(m, c, &p.path, why, pen);
        }
    }
}

/// Draws the files pane of `c` into the details' body.
pub(crate) fn draw(m: &Model, c: &Container, pen: &mut Pen<'_>) {
    let Some(f) = &m.files else { return };
    if let Some(p) = &f.preview {
        preview(m, c, p, pen);
        return;
    }
    match &f.folder {
        Folder::Reading => path_row(&f.path, words::READING, pen),
        Folder::Listed(l) => {
            path_row(&l.path, said::VIEW_ONLY, pen);
            listing(m, f, l, pen);
        }
        Folder::Refused(why) => {
            path_row(&f.path, "", pen);
            refused(m, c, &f.path, why, pen);
        }
    }
}
