//! Drawing a log (storyboard tui-05): its first line, the lines that fit above the keys, the keys.

use crate::draw::Pen;
use crate::logs::Logs;
use crate::model::Model;
use doze_containers_view::logs::{self as words, Showing};
use doze_containers_view::text::middle;
use doze_containers_view::top::actions;
use doze_containers_view::{Line, Tone};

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
    let found = logs.found();
    head(m, logs, found.len(), pen);
    let height = pen.area.height;
    let (shown, cursor) = window(m, logs, &found, pen);
    let mut y = 1;
    for line in &shown {
        pen.put(y, line);
        y += 1;
    }
    if cursor && y < height.saturating_sub(1) {
        pen.put(y, &Line::of(" ").bright("▏"));
    }
    // Over the top line: what failed matters more than the oldest line in sight.
    if let Some((why, _)) = &m.refused {
        pen.put(1, &Line::of(" ".repeat(usize::from(pen.area.width))));
        pen.put(1, &Line::of(" ").span(Tone::Bad, why.clone()));
    }
    legend(logs, pen);
}

/// The first line: whose log it is, and how it stands.
fn head(m: &Model, logs: &Logs, found: usize, pen: &mut Pen<'_>) {
    let container = m.containers.iter().find(|c| c.id == logs.id);
    let name = container.map_or("(removed)", |c| c.name.as_str());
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
    let Some(c) = container else { return };
    let showing = Showing {
        following: logs.following,
        open: logs.open,
        kept: logs.lines.len(),
        found: (!logs.search.text.is_empty()).then_some(found),
    };
    let state = said.unwrap_or_else(|| words::state(c, &showing));
    let width = usize::from(pen.area.width);
    if head.width() + 2 + state.width() < width {
        let x = u16::try_from(width - state.width() - 1).unwrap_or(0);
        let drawn = pen.paint.line(&state);
        pen.buf
            .set_line(pen.area.x + x, pen.area.y, &drawn, pen.area.width - x);
    }
}

/// The rows between the head and the keys, and whether the next line's place is marked under them.
fn window(m: &Model, logs: &Logs, found: &[&str], pen: &Pen<'_>) -> (Vec<Line>, bool) {
    let room = usize::from(pen.area.height.saturating_sub(2));
    let width = usize::from(pen.area.width.saturating_sub(2));
    let zone = (logs.id != crate::logs::ENGINE).then_some(m.zone);
    // The window ends `up` lines above the end; it is filled from there back.
    let end = found.len().saturating_sub(logs.up);
    let mut shown: Vec<Line> = Vec::new();
    for line in found.iter().take(end).rev() {
        let mut piece = stamped_rows(line, zone, width, logs.wrapped);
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
    for line in found.iter().skip(end) {
        if shown.len() >= room {
            break;
        }
        shown.extend(stamped_rows(line, zone, width, logs.wrapped));
    }
    shown.truncate(room);
    (shown, cursor)
}

fn legend(logs: &Logs, pen: &mut Pen<'_>) {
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
    for k in words::legend(logs.following, logs.wrapped) {
        l = l.text(" ").bright(k.key).text(format!(" {} ", k.does));
    }
    pen.put(last, &l);
}
