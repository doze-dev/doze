//! A panel: a rounded frame with its name in the top edge, what is said of it at the right, and a note in the bottom
//! edge. The inside is its caller's.

use crate::draw::Pen;
use doze_containers_view::Line;
use ratatui_core::layout::Rect;
use ratatui_core::style::Style;

/// Draws the frame of the panel at `r`, in `edge`. `right` and `note` are left out where the edge has no room.
pub(crate) fn frame(
    pen: &mut Pen<'_>,
    r: Rect,
    title: &Line,
    right: &Line,
    note: &Line,
    edge: Style,
) {
    if r.width < 4 || r.height < 2 {
        return;
    }
    let (last_x, last_y) = (r.x + r.width - 1, r.y + r.height - 1);
    let across = "─".repeat(usize::from(r.width - 2));
    pen.text(r.x, r.y, &format!("╭{across}╮"), edge);
    pen.text(r.x, last_y, &format!("╰{across}╯"), edge);
    for y in r.y + 1..last_y {
        pen.text(r.x, y, "│", edge);
        pen.text(last_x, y, "│", edge);
    }
    let room = usize::from(r.width - 4);
    let titled = set_in(pen, r.x + 2, r.y, title, room);
    let right_width = right.width();
    if right_width > 0 && titled + right_width + 3 <= room {
        let x = last_x.saturating_sub(u16::try_from(right_width + 3).unwrap_or(0));
        set_in(pen, x, r.y, right, right_width + 2);
    }
    if note.width() > 0 {
        set_in(pen, r.x + 2, last_y, note, room);
    }
}

/// Writes `line` into an edge with a blank each side; how many columns it took.
fn set_in(pen: &mut Pen<'_>, x: u16, y: u16, line: &Line, room: usize) -> usize {
    if line.width() == 0 || room < 3 {
        return 0;
    }
    let line = line.clone().cut(room - 2);
    let spaced = Line::of(" ").then(line).text(" ");
    let width = spaced.width();
    pen.at(x, y, u16::try_from(width).unwrap_or(0), &spaced);
    width
}
