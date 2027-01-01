//! Drawing a log: its first line, the lines that fit above the keys, the keys.

use crate::draw::{Pen, keys_line};
use crate::logs::Logs;
use crate::model::Model;
use doze_containers_view::logs::{self as words, Showing};
use doze_containers_view::text::middle;
use doze_containers_view::top::{Key, actions};
use doze_containers_view::{Line, Tone};
use ratatui_core::layout::Rect;

/// The rows a line takes: itself, cut at the window's edge, or its pieces when lines are wrapped.
fn rows(line: &str, width: usize, wrapped: bool) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    if !wrapped && chars.len() > width {
        let kept = chars.into_iter().take(width.saturating_sub(1));
        return vec![kept.chain(['…']).collect()];
    }
    if chars.len() <= width || width == 0 {
        return vec![chars.into_iter().take(width.max(1)).collect()];
    }
    chars.chunks(width).map(|c| c.iter().collect()).collect()
}

/// The rows of a kept line: its time dim in front (`17:20:01`, when the engine stamped it), then the text; a
/// wrapped line's further rows stand under the text, not under the time. `zone` is `None` for the engine's own log,
/// drawn as written; `Some(None)` says the times in UTC.
fn stamped_rows(line: &str, zone: Option<Option<i32>>, width: usize, wrapped: bool) -> Vec<Line> {
    let (time, text) = match zone {
        Some(zone) => words::stamped(line, zone),
        None => (None, line),
    };
    let Some(time) = time else {
        return rows(line, width, wrapped)
            .into_iter()
            .map(|r| Line::of(format!(" {r}")))
            .collect();
    };
    let gap = time.chars().count() + 1;
    rows(text, width.saturating_sub(gap), wrapped)
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let front = if i == 0 {
                time.clone()
            } else {
                " ".repeat(gap - 1)
            };
            Line::of(" ").dim(front).text(format!(" {r}"))
        })
        .collect()
}

pub(crate) fn draw(m: &Model, logs: &Logs, pen: &mut Pen<'_>) {
    let lines = logs.shown();
    head(m, logs, logs.found().len(), pen);
    let height = pen.area.height;
    let room = usize::from(pen.area.height.saturating_sub(2));
    let width = usize::from(pen.area.width.saturating_sub(2));
    let (shown, cursor) = window(m, logs, &lines, (room, width));
    let mut y = 1;
    for (line, marked) in &shown {
        pen.put(y, line);
        if *marked {
            pen.band(Rect::new(0, y, pen.area.width, 1));
        }
        y += 1;
    }
    if cursor && y < height.saturating_sub(1) {
        pen.put(y, &Line::of(" ").bright("▏"));
    }
    // Over the top line: what failed matters more than the oldest line in sight.
    let refused = m.refused.as_ref();
    let refused = refused.map(|(why, _)| Line::of(" ").span(Tone::Bad, why.clone()));
    if let Some(wrong) = refused.or_else(|| crate::draw::silent(m)) {
        pen.put(1, &Line::of(" ".repeat(usize::from(pen.area.width))));
        pen.put(1, &wrong);
    }
    legend(logs, pen);
}

/// The first line: whose log it is, and how it stands.
fn head(m: &Model, logs: &Logs, found: usize, pen: &mut Pen<'_>) {
    let container = m.containers.iter().find(|c| c.id == logs.id);
    // One that is no more keeps the name it had.
    let had = m.pointed.iter().find(|(id, _)| *id == logs.id);
    let had = had.map_or("(removed)", |(_, name)| name.as_str());
    let name = container.map_or(had, |c| c.name.as_str());
    let head = if logs.id == crate::logs::ENGINE {
        words::crumbs(&m.inv, &actions::engine_log_steps())
    } else {
        let room = usize::from(pen.area.width).saturating_sub(40).max(16);
        words::crumbs(&m.inv, &[&middle(name, room), "logs"])
    };
    pen.put(0, &head);
    pen.pill(0, &head, m.inv.program());
    // What a key just did (a file saved) is said here until the next key; otherwise the log's state.
    let said = logs.said.as_ref();
    let said = said.map(|said| Line::new().span(Tone::Good, said.clone()));
    if let (true, Some(e)) = (logs.id == crate::logs::ENGINE, &m.engine) {
        let state = said.unwrap_or_else(|| doze_containers_view::engine::state(e.vm));
        pen.put_right_line(0, head.width(), &state);
        return;
    }
    let Some(c) = container else {
        let state = said.unwrap_or_else(|| words::removed(logs.lines.len()));
        pen.put_right_line(0, head.width(), &state);
        return;
    };
    let showing = Showing {
        following: logs.following,
        open: logs.open,
        kept: logs.lines.len(),
        found: (!logs.search.text.is_empty()).then_some(found),
    };
    let at = logs.mark.map(|at| {
        let found = logs.matches();
        let n = found.iter().position(|m| *m == at).map_or(0, |n| n + 1);
        words::match_at(n, found.len())
    });
    let width = usize::from(pen.area.width);
    let fits = |l: &Line| head.width() + 2 + l.width() < width;
    let state = said
        .or(at)
        .or_else(|| paused(logs, showing.found, &words::state(c, &showing), fits))
        .unwrap_or_else(|| {
            let state = words::state(c, &showing);
            let fast = state.clone().text(words::too_fast(logs.skipped));
            Some(fast)
                .filter(|l| logs.skipped > 0 && fits(l))
                .unwrap_or(state)
        });
    if fits(&state) {
        let x = u16::try_from(width - state.width() - 1).unwrap_or(0);
        let drawn = pen.paint.line(&state);
        pen.buf
            .set_line(pen.area.x + x, pen.area.y, &drawn, pen.area.width - x);
    }
}

/// What is said of a log that is paused while lines came: the fullest that `fits` of how its container stands (the
/// start of `state`) and how many came, then only how many. `None`: it is followed, or nothing came.
fn paused(
    logs: &Logs,
    found: Option<usize>,
    state: &Line,
    fits: impl Fn(&Line) -> bool,
) -> Option<Line> {
    if logs.following || logs.came == 0 {
        return None;
    }
    let said = words::paused(logs.came, logs.came - logs.missed, logs.lines.len(), found);
    let stands = Line(state.0.first().cloned().into_iter().collect());
    let whole = said
        .iter()
        .map(|s| stands.clone().text(format!(" · {s}")))
        .find(&fits);
    whole.or_else(|| said.iter().map(|s| Line::of(s.clone())).find(&fits))
}

/// A row with what the search matched lit, and `›` before the match stepped to (seen without colour too).
fn lit(row: Line, want: &str, marked: bool) -> Line {
    let want: Vec<char> = want.chars().flat_map(char::to_lowercase).collect();
    let mut out = Line::new();
    for (n, mut span) in row.0.into_iter().enumerate() {
        // Every row starts with a space: the mark takes its place.
        if n == 0 && marked {
            span.text = span.text.chars().skip(1).collect();
            out = out.span(Tone::Warn, "›");
        }
        if want.is_empty() || span.tone != Tone::Text {
            out = out.span(span.tone, span.text);
            continue;
        }
        let text: Vec<char> = span.text.chars().collect();
        let same = |a: &char, b: &char| a.to_lowercase().next() == Some(*b);
        let (mut from, mut at) = (0, 0);
        while at + want.len() <= text.len() {
            let here = text.get(at..at + want.len()).unwrap_or_default();
            if here.iter().zip(&want).all(|(a, b)| same(a, b)) {
                let before = text.get(from..at).unwrap_or_default();
                out = out.span(span.tone, before.iter().collect::<String>());
                out = out.span(Tone::Warn, here.iter().collect::<String>());
                at += want.len();
                from = at;
            } else {
                at += 1;
            }
        }
        let rest = text.get(from..).unwrap_or_default();
        out = out.span(span.tone, rest.iter().collect::<String>());
    }
    out
}

/// The lines of a log in `room` rows of `width` columns, each with whether it is the match stepped to; and
/// whether the next line's place is marked under them.
pub(crate) fn window(
    m: &Model,
    logs: &Logs,
    found: &[&str],
    (room, width): (usize, usize),
) -> (Vec<(Line, bool)>, bool) {
    let zone = (logs.id != crate::logs::ENGINE).then_some(m.zone);
    // The window ends `up` lines above the end; it is filled from there back.
    let end = found.len().saturating_sub(logs.up);
    let rows_of = |n: usize, line: &str| {
        let marked = logs.mark == Some(n);
        let rows = stamped_rows(line, zone, width, logs.wrapped).into_iter();
        rows.map(|r| (lit(r, &logs.search.text, marked), marked))
            .collect::<Vec<_>>()
    };
    let mut shown: Vec<(Line, bool)> = Vec::new();
    for (n, line) in found.iter().enumerate().take(end).rev() {
        let mut piece = rows_of(n, line);
        piece.reverse();
        shown.extend(piece);
        if shown.len() >= room {
            break;
        }
    }
    // While following, the row after the last line is where the next one will appear.
    let cursor = logs.following && logs.up == 0;
    shown.truncate(room.saturating_sub(usize::from(cursor)));
    shown.reverse();
    // At the top there may be rows to spare: the lines after fill them.
    for (n, line) in found.iter().enumerate().skip(end) {
        if shown.len() >= room {
            break;
        }
        shown.extend(rows_of(n, line));
    }
    shown.truncate(room);
    (shown, cursor)
}

/// A log's keys on the last row, with what is searched for in front of them.
pub(crate) fn legend(logs: &Logs, pen: &mut Pen<'_>) {
    let last = pen.area.height.saturating_sub(1);
    if last == 0 {
        return;
    }
    let mut l = Line::new();
    if logs.search.typing || !logs.search.text.is_empty() {
        let cursor = if logs.search.typing { "▏" } else { "" };
        l = l
            .text(" ")
            .bright("/")
            .span(Tone::Warn, logs.search.text.clone())
            .bright(cursor)
            .text("  ");
    }
    let step = if logs.search.text.is_empty() || logs.search.typing {
        None
    } else if logs.mark.is_some() {
        Some("matches only")
    } else {
        Some("clear search")
    };
    // A narrow window gives up the keys before the way out, and the search keeps its place in front of them.
    // One less: each key is followed by a space, which at the very edge would be cut with a `…`.
    let room = usize::from(pen.area.width).saturating_sub(l.width() + 1);
    let mut keys = words::legend(logs.following, logs.wrapped, step);
    // `?` works here too, and is said where that costs no other key its place.
    let sheet = Key {
        key: "?",
        does: "keys".to_owned(),
    };
    let every = keys_line(&keys, usize::MAX - 1).width() + 8;
    if every <= room && !logs.search.typing {
        keys.insert(keys.len().saturating_sub(1), sheet);
    }
    let keys = keys_line(&keys, room);
    pen.put(last, &l.then(keys));
}
