//! The search box, over the screen it was opened from, which goes quiet behind it: what is typed, then what was
//! found under a heading for each kind, the list scrolling with the row Enter acts on and its edge saying how much
//! is out of sight.

use crate::draw::Pen;
use crate::draw_panel::frame;
use crate::model::Model;
use crate::paint::Ink;
use crate::palette::{Item, Palette, items};
use doze_containers_view::Line;
use doze_containers_view::text::middle;
use doze_containers_view::top::search;
use ratatui_core::layout::Rect;
use ratatui_core::style::{Color, Modifier, Style};

/// How far a thing found stands in from its heading.
const INDENT: usize = 2;

/// A row of the list: a kind's heading, or the item at this place among those found.
enum Row<'a> {
    Heading(&'static str),
    Found(usize, &'a Item),
}

/// What was found as rows, a heading before the first of each kind.
fn rows(found: &[Item]) -> Vec<Row<'_>> {
    let mut out = Vec::new();
    let mut last = None;
    for (n, item) in found.iter().enumerate() {
        if last != Some(item.kind) {
            out.push(Row::Heading(item.kind.heading()));
            last = Some(item.kind);
        }
        out.push(Row::Found(n, item));
    }
    out
}

/// How many of `rows` are things found, not headings.
fn found_in(rows: &[Row<'_>]) -> usize {
    rows.iter().filter(|r| matches!(r, Row::Found(..))).count()
}

/// Where the box stands in a window of `w` by `h` with `rows` rows to show; `None`: there is no room for it.
fn place((w, h): (u16, u16), rows: usize) -> Option<Rect> {
    let width = w.saturating_sub(4).min(72);
    let tall = u16::try_from(rows.max(1)).unwrap_or(u16::MAX);
    let height = tall.saturating_add(4).min(h.saturating_sub(2)).min(20);
    (width >= 30 && height >= 5)
        .then(|| Rect::new((w - width) / 2, (h - height) / 3, width, height))
}

/// The columns a row's words have at most in a box as wide as `r`.
fn words_room(r: Rect) -> usize {
    usize::from(r.width - 4).saturating_sub(INDENT + 2)
}

/// Whether the row of `title`, among `found`, shows all of it in a window of `size` (`None`: the window's owner has
/// not said, as in a test).
pub(crate) fn shows_whole(size: Option<(u16, u16)>, found: &[Item], title: &str) -> bool {
    size.is_none_or(|size| {
        place(size, rows(found).len()).is_some_and(|r| title.chars().count() <= words_room(r))
    })
}

pub(crate) fn draw(m: &Model, open: &Palette, pen: &mut Pen<'_>) {
    let (w, h) = (pen.area.width, pen.area.height);
    let found = items(m, &open.typed);
    let listed = rows(&found);
    let Some(r) = place((w, h), listed.len()) else {
        return;
    };
    let quiet = pen.paint.ink(Ink::Line);
    if pen.paint.color {
        pen.tint(Rect::new(0, 0, w, h), quiet.bg(Color::Reset));
    }
    for y in r.y..r.y + r.height {
        pen.text(r.x, y, &" ".repeat(usize::from(r.width)), Style::reset());
    }
    let inner = usize::from(r.width - 4);
    let room = usize::from(r.height - 4);
    // The list stands so that the row Enter acts on is its last at most; near the top its heading is in sight too.
    let at = open.at(&found);
    let chosen = listed
        .iter()
        .position(|row| matches!(row, Row::Found(n, _) if *n == at))
        .unwrap_or(0);
    let first = (chosen + 1).saturating_sub(room);
    let above = found_in(listed.get(..first).unwrap_or_default());
    let below = found_in(listed.get(first + room..).unwrap_or_default());
    let asked = !open.typed.trim().is_empty();
    let count = if asked && !found.is_empty() {
        Line::new().dim(search::found(found.len()))
    } else {
        Line::new()
    };
    let note = Line::new().dim(search::more(above, below));
    let edge = pen.paint.ink(Ink::Accent);
    let title = Line::new().bright(search::TITLE);
    frame(pen, r, &title, &count, &note, edge);
    let mut typed = Line::of("› ").bright(open.typed.clone()).bright("▏");
    if open.typed.is_empty() {
        typed = typed.dim(format!(" {}", search::HINT));
    }
    pen.at(r.x + 2, r.y + 1, r.width - 4, &typed.cut(inner));
    pen.text(r.x + 2, r.y + 2, &"─".repeat(inner), quiet);
    if found.is_empty() {
        let none = Line::new().dim(search::NOTHING);
        pen.at(r.x + 2, r.y + 3, r.width - 4, &none.cut(inner));
        return;
    }
    for (n, listed) in listed.iter().skip(first).take(room).enumerate() {
        let y = r.y + 3 + u16::try_from(n).unwrap_or(0);
        match listed {
            Row::Heading(kind) => pen.at(r.x + 2, y, r.width - 4, &Line::new().dim(*kind)),
            Row::Found(n, item) => row(item, *n == at, r, y, pen),
        }
    }
}

/// One thing found, under its heading: its name, a hint where there is room, and the band when it is the one Enter
/// acts on. A name too long for its row keeps both its ends.
fn row(item: &Item, chosen: bool, r: Rect, y: u16, pen: &mut Pen<'_>) {
    let inner = usize::from(r.width - 4).saturating_sub(INDENT);
    // The hint goes before the name is cut.
    let fits = item.title.chars().count() + item.detail.chars().count() + 2 <= inner;
    let detail = if fits {
        item.detail.clone()
    } else {
        String::new()
    };
    let title = middle(&item.title, words_room(r) - detail.chars().count());
    let pad = inner.saturating_sub(title.chars().count() + detail.chars().count());
    let line = Line::of(" ".repeat(INDENT))
        .text(title)
        .text(" ".repeat(pad))
        .dim(detail);
    pen.at(r.x + 2, y, r.width - 4, &line);
    if chosen {
        pen.band(Rect::new(r.x + 1, y, r.width - 2, 1));
        let words = Rect::new(r.x + 2, y, r.width - 4, 1);
        pen.tint(words, Style::new().add_modifier(Modifier::BOLD));
    }
}
