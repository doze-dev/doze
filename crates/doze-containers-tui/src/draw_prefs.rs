//! The settings screen, drawn: one row a setting, the selected one with its choices or the value being typed
//! under it, and what a person should know about each.

use crate::draw::Pen;
use crate::draw_screens::{body, foot, head, notice};
use crate::model::Model;
use doze_containers_view::settings::{self, Row};
use doze_containers_view::top::Key;
use doze_containers_view::top::shelf_view::{self, View};
use doze_containers_view::{Line, Tone};

/// The column values start at: the longest label and a gap.
const VALUES: usize = 13;

fn under(text: Line) -> Line {
    Line::of(" ".repeat(VALUES + 1)).then(text)
}

/// The lines of one row: itself, then for the selected one its choices or what is typed, then its notes.
fn lines(m: &Model, row: &Row, selected: bool, width: usize) -> Vec<Line> {
    let warm = m.engine.as_ref().and_then(|e| e.warm_secs);
    let mut out = Vec::new();
    let label = format!(" {:<VALUES$}", row.label);
    match (&m.prefs.edit, selected) {
        (Some(typed), true) => {
            let value = Line::new().span(Tone::Warn, typed.clone()).bright("▏");
            out.push(Line::new().bright(label).then(value));
            out.push(under(Line::new().dim(settings::hint(row.label))));
        }
        _ => {
            let label = if selected {
                Line::new().bright(label)
            } else {
                Line::new().dim(label)
            };
            out.push(label.then(row.value.clone()));
            let view = m.prefs.view.as_deref();
            let choices = view.and_then(|v| settings::choices(row.label, v, warm));
            if let (true, Some(choices)) = (selected, choices) {
                out.push(under(choices));
            }
        }
    }
    for note in &row.notes {
        let mark = if note.warns {
            Line::new().span(Tone::Warn, "! ")
        } else {
            Line::new().dim("· ")
        };
        // A note is read to its end (it often ends in the command that settles it): it wraps under itself.
        let room = width.saturating_sub(VALUES + 4).max(20);
        for (n, part) in Line::new()
            .dim(note.text.clone())
            .wrap(room)
            .into_iter()
            .enumerate()
        {
            let lead = if n == 0 { mark.clone() } else { Line::of("  ") };
            out.push(under(lead.then(part)));
        }
    }
    out
}

fn keys(m: &Model, rows: &[Row]) -> Vec<Key> {
    let key = |key, does: &str| Key {
        key,
        does: does.to_owned(),
    };
    if m.prefs.edit.is_some() {
        return vec![key("⏎", "keep it"), key("esc", "leave it as it was")];
    }
    let mut keys = shelf_view::plain_legend();
    if m.prefs.view.is_none() {
        return keys;
    }
    let warm = m.engine.as_ref().and_then(|e| e.warm_secs);
    let stepped = rows.get(m.prefs.row).is_some_and(|r| {
        let view = m.prefs.view.as_deref();
        view.is_some_and(|v| settings::choices(r.label, v, warm).is_some())
    });
    let mut own = vec![key("↑↓", "move")];
    if stepped {
        own.push(key("[ ]", "change"));
    }
    own.push(key("⏎", "type a value"));
    keys.splice(0..0, own);
    keys
}

pub(crate) fn screen(m: &Model, pen: &mut Pen<'_>) {
    head(m, &[View::Settings.name()], &Line::new(), pen);
    notice(m, None, pen);
    let rows = m.settings_rows();
    {
        let mut pen = body(pen, "Settings");
        if rows.is_empty() {
            let waiting = match m.link {
                crate::model::Link::Up => " Reading the engine's settings…",
                crate::model::Link::Down(_) => {
                    " The engine does not answer: its settings cannot be read."
                }
            };
            pen.put(0, &Line::new().dim(waiting));
        }
        let mut y = 0_u16;
        for (n, row) in rows.iter().enumerate() {
            let selected = n == m.prefs.row;
            let width = usize::from(pen.area.width);
            for (at, line) in lines(m, row, selected, width).iter().enumerate() {
                let line = line.clone().cut(width);
                if selected && at == 0 {
                    pen.put_selected(y, &line);
                } else {
                    pen.put(y, &line);
                }
                y = y.saturating_add(1);
            }
        }
    }
    foot(m, &keys(m, &rows), pen);
}
