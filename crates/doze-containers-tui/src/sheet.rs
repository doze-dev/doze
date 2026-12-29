//! The sheet of keys (`?`), over whatever screen it was opened from: which screen that is, how far down the sheet
//! stands where the window does not hold all of it, and its drawing.

use crate::draw::{Pen, keys_line};
use crate::logs::ENGINE;
use crate::model::Model;
use crate::msg::Key;
use crate::screens::Screen;
use crate::update::PAGE;
use doze_containers_view::Line;
use doze_containers_view::top::details::Pane;
use doze_containers_view::top::keys::{self, Place};
use doze_containers_view::top::stack::Part;

/// What is on screen under the sheet.
fn place(m: &Model) -> Place {
    if let Some(logs) = &m.logs {
        return if logs.id == ENGINE {
            Place::EngineLog
        } else {
            Place::Log
        };
    }
    match &m.screen {
        Screen::Containers => Place::Containers,
        Screen::Details { pane, .. } => match pane {
            Pane::Facts => Place::Details,
            Pane::Env | Pane::Inspect => Place::Text,
            Pane::Files if m.files.as_ref().is_some_and(|f| f.preview.is_some()) => Place::Preview,
            Pane::Files => Place::Files,
        },
        Screen::Images => Place::Images,
        Screen::Volumes => Place::Volumes,
        Screen::Disk => Place::Disk,
        Screen::Engine => Place::Engine,
        Screen::Settings => Place::Settings,
        Screen::Stack(_) => match m.stack.as_ref().map(|s| s.focus) {
            Some(Part::File) => Place::StackFile,
            Some(Part::Logs) => Place::GroupLog,
            _ => Place::Services,
        },
    }
}

/// The sheet's lines in a window of `width` by `height`, and how many of them it shows at once.
fn laid_out(m: &Model, (width, height): (u16, u16)) -> (Vec<Line>, usize) {
    let mut lines = keys::sheet(place(m), &m.inv, usize::from(width));
    let room = usize::from(height.saturating_sub(1));
    // A short window loses the blank rows first, then gives a row up to say how much is out of sight.
    if lines.len() > room {
        lines.retain(|l| l.width() > 0);
    }
    let rows = if lines.len() > room {
        room.saturating_sub(1).max(1)
    } else {
        room
    };
    (lines, rows)
}

/// A key while the sheet is open: those that move scroll it where there is more of it; any other closes it and does
/// nothing else.
pub(crate) fn on_key(m: &mut Model, key: Key) {
    let Some(down) = m.sheet else { return };
    let most = m.size.map_or(0, |size| {
        let (lines, rows) = laid_out(m, size);
        lines.len().saturating_sub(rows)
    });
    let page = PAGE.unsigned_abs();
    m.sheet = match key {
        Key::Down | Key::Char('j') => Some((down + 1).min(most)),
        Key::Up | Key::Char('k') => Some(down.min(most).saturating_sub(1)),
        Key::PageDown => Some((down + page).min(most)),
        Key::PageUp => Some(down.min(most).saturating_sub(page)),
        Key::Home | Key::Char('g') => Some(0),
        Key::End | Key::Char('G') => Some(most),
        _ => None,
    };
}

pub(crate) fn draw(m: &Model, down: usize, pen: &mut Pen<'_>) {
    let (lines, rows) = laid_out(m, (pen.area.width, pen.area.height));
    let most = lines.len().saturating_sub(rows);
    let down = down.min(most);
    for (y, line) in (0..).zip(lines.iter().skip(down).take(rows)) {
        pen.put(y, line);
    }
    if most > 0 {
        let note = crate::draw_screens::out_of_sight(down, most - down);
        pen.put(u16::try_from(rows).unwrap_or(u16::MAX), &note);
    }
    let keys = keys_line(&keys::legend(most > 0), usize::from(pen.area.width));
    pen.put_keys(pen.area.height.saturating_sub(1), &keys);
}
