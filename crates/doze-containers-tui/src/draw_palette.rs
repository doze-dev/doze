//! The action search box, over the screen it was opened from, which goes quiet behind it.

use crate::draw::Pen;
use crate::draw_panel::frame;
use crate::model::Model;
use crate::paint::Ink;
use crate::palette::{Item, Palette, items};
use doze_containers_view::Line;
use doze_containers_view::text::middle;
use ratatui_core::layout::Rect;
use ratatui_core::style::{Color, Modifier, Style};

pub(crate) fn draw(m: &Model, open: &Palette, pen: &mut Pen<'_>) {
    let (w, h) = (pen.area.width, pen.area.height);
    let found = items(m, &open.typed);
    let width = w.saturating_sub(4).min(72);
    let rows = u16::try_from(found.len().max(1)).unwrap_or(u16::MAX);
    let height = rows.saturating_add(4).min(h.saturating_sub(2)).min(20);
    if width < 30 || height < 5 {
        return;
    }
    let r = Rect::new((w - width) / 2, (h - height) / 3, width, height);
    let quiet = pen.paint.ink(Ink::Line);
    if pen.paint.color {
        pen.tint(Rect::new(0, 0, w, h), quiet.bg(Color::Reset));
    }
    for y in r.y..r.y + r.height {
        pen.text(r.x, y, &" ".repeat(usize::from(r.width)), Style::reset());
    }
    let edge = pen.paint.ink(Ink::Accent);
    frame(
        pen,
        r,
        &Line::new().bright("Do anything"),
        &Line::new(),
        &Line::new(),
        edge,
    );
    let inner = usize::from(r.width - 4);
    let typed = Line::of("› ").bright(open.typed.clone()).bright("▏");
    pen.at(r.x + 2, r.y + 1, r.width - 4, &typed);
    pen.text(r.x + 2, r.y + 2, &"─".repeat(inner), quiet);
    if found.is_empty() {
        pen.at(
            r.x + 2,
            r.y + 3,
            r.width - 4,
            &Line::new().dim("nothing is called that"),
        );
        return;
    }
    let room = usize::from(r.height - 4);
    let at = open.at(&found);
    let first = (at + 1).saturating_sub(room);
    let below = found.len().saturating_sub(first + room);
    if below > 0 {
        let note = Line::new().dim(format!("↓ {below} more"));
        frame(
            pen,
            r,
            &Line::new().bright("Do anything"),
            &Line::new(),
            &note,
            edge,
        );
    }
    for (n, item) in found.iter().skip(first).take(room).enumerate() {
        let y = r.y + 3 + u16::try_from(n).unwrap_or(0);
        row(item, first + n == at, r, y, pen);
    }
}

/// One action found: its name, a hint where there is room, and the band when it is the one Enter runs.
fn row(item: &Item, chosen: bool, r: Rect, y: u16, pen: &mut Pen<'_>) {
    let inner = usize::from(r.width - 4);
    // The hint goes before the name is cut.
    let fits = item.title.chars().count() + item.detail.chars().count() + 2 <= inner;
    let detail = if fits {
        item.detail.clone()
    } else {
        String::new()
    };
    let title = middle(
        &item.title,
        inner.saturating_sub(detail.chars().count() + 2),
    );
    let pad = inner.saturating_sub(title.chars().count() + detail.chars().count());
    let line = Line::of(title).text(" ".repeat(pad)).dim(detail);
    pen.at(r.x + 2, y, r.width - 4, &line);
    if chosen {
        pen.band(Rect::new(r.x + 1, y, r.width - 2, 1));
        let words = Rect::new(r.x + 2, y, r.width - 4, 1);
        pen.tint(words, Style::new().add_modifier(Modifier::BOLD));
    }
}
