//! Drawing a model: the header, the line of counts (or the filter), the grouped table and the legend. Every word
//! is the view crate's; here they are placed, cut to the window and coloured. Nothing wraps.

use crate::model::{Link, Model};
use crate::paint::Paint;
use doze_containers_view::top::{self, Group, Shape, TopRow};
use doze_containers_view::{Line, Tone};
use ratatui_core::buffer::Buffer;
use ratatui_core::layout::Rect;
use ratatui_core::terminal::Frame;

/// The rows above the table: the header, the counts, a blank line.
const ABOVE: u16 = 3;

/// One line of the screen being drawn.
pub(crate) struct Pen<'a> {
    pub(crate) buf: &'a mut Buffer,
    pub(crate) area: Rect,
    pub(crate) paint: Paint,
}

impl Pen<'_> {
    /// Writes `line` on row `y`, cut at the window's edge.
    pub(crate) fn put(&mut self, y: u16, line: &Line) {
        if y < self.area.height {
            let drawn = self.paint.line(line);
            self.buf
                .set_line(self.area.x, self.area.y + y, &drawn, self.area.width);
        }
    }

    /// Writes `text` so that it ends one column before the window's right edge, if there is room after `used`.
    pub(crate) fn put_right(&mut self, y: u16, used: usize, tone: Tone, text: &str) {
        let width = usize::from(self.area.width);
        let len = text.chars().count();
        if y >= self.area.height || used + 2 + len + 1 > width {
            return;
        }
        let x = u16::try_from(width - len - 1).unwrap_or(0);
        self.buf.set_string(
            self.area.x + x,
            self.area.y + y,
            text,
            self.paint.tone(tone),
        );
    }
}

fn pad(l: Line, width: usize) -> Line {
    let fill = width.saturating_sub(l.width());
    l.text(" ".repeat(fill))
}

fn header(m: &Model, pen: &mut Pen<'_>) {
    let version = m
        .engine
        .as_ref()
        .map_or(m.version.as_str(), |e| e.version.as_str());
    let left = match (&m.link, &m.engine) {
        (Link::Down(why), _) => top::not_answering(why, &m.inv).0,
        (Link::Up, None) => Line::of(format!(" {}", m.inv.program())),
        (Link::Up, Some(e)) => {
            let woke = m.woke.as_ref().map(|w| {
                let of = w.container.as_ref();
                let woken = of.and_then(|id| m.containers.iter().find(|c| c.id == *id));
                (&w.wake, woken)
            });
            let turning = m
                .now_ms
                .saturating_sub(m.waking_since_ms.unwrap_or(m.now_ms));
            top::header(e, woke, &m.containers, &m.inv, (m.now_ms, turning))
        }
    };
    pen.put(0, &left);
    pen.put_right(0, left.width(), Tone::Text, version);
}

/// The second row: the filter while there is one, else what the engine refused, else the counts.
fn second(m: &Model, groups: &[Group], pen: &mut Pen<'_>) {
    if m.filter.typing || !m.filter.text.is_empty() {
        let cursor = if m.filter.typing { "▏" } else { "" };
        let l = Line::of(" ")
            .bright("/")
            .span(Tone::Warn, m.filter.text.clone())
            .bright(cursor);
        pen.put(1, &l);
        let shown: usize = groups.iter().map(|g| g.rows.len()).sum();
        let count = top::filter_count(shown, m.containers.len());
        pen.put_right(1, l.width(), Tone::Text, &count);
        return;
    }
    let l = match (&m.link, &m.refused) {
        (Link::Down(why), _) => top::not_answering(why, &m.inv).1,
        (Link::Up, Some((why, _))) => Line::of(" ").span(Tone::Bad, why.clone()),
        (Link::Up, None) => top::summary(
            &m.containers,
            &m.stats,
            m.engine.as_ref(),
            m.disk.as_ref(),
            (m.os, m.now_ms),
        ),
    };
    pen.put(1, &l);
}

fn titles(shape: &Shape) -> Line {
    let mut text = " ".repeat(top::MARGIN);
    for (column, width) in &shape.columns {
        text.push_str(&format!("{:<width$}", column.title()));
    }
    Line::new().dim(text.trim_end().to_owned())
}

fn row(r: &TopRow, shape: &Shape) -> Line {
    let mark = if r.dim() { Tone::Dim } else { r.row.mark.tone };
    let mut l = Line::of("   ").span(mark, r.row.mark.glyph).text(" ");
    for (column, width) in &shape.columns {
        l = l.then(pad(r.cell(*column, shape.host_only), *width));
    }
    l
}

/// What stands on one row of the table.
enum Entry<'a> {
    Heading(&'a str),
    Row(&'a TopRow),
}

fn table(m: &Model, groups: &[Group], pen: &mut Pen<'_>) {
    let shape = top::shape(groups, usize::from(pen.area.width));
    pen.put(ABOVE, &titles(&shape));
    let entries: Vec<Entry<'_>> = groups
        .iter()
        .flat_map(|g| {
            std::iter::once(Entry::Heading(&g.heading)).chain(g.rows.iter().map(Entry::Row))
        })
        .collect();
    // The rows between the titles and the legend (with a blank line above it); the selection is kept in sight.
    let room = usize::from(pen.area.height.saturating_sub(ABOVE + 3));
    let at = entries
        .iter()
        .position(|e| matches!(e, Entry::Row(r) if Some(&r.id) == m.selected.as_ref()))
        .unwrap_or(0);
    let first = (at + 1).saturating_sub(room);
    for (n, entry) in entries.iter().skip(first).take(room).enumerate() {
        let y = ABOVE + 1 + u16::try_from(n).unwrap_or(u16::MAX - ABOVE - 1);
        match entry {
            Entry::Heading(h) => pen.put(y, &Line::new().dim(format!(" {h}"))),
            Entry::Row(r) if Some(&r.id) == m.selected.as_ref() => {
                let width = usize::from(pen.area.width);
                pen.put(y, &Line::of(pad(row(r, &shape), width).plain()));
                let band = Rect::new(pen.area.x, pen.area.y + y, pen.area.width, 1);
                pen.buf.set_style(band, pen.paint.selected());
            }
            Entry::Row(r) => pen.put(y, &row(r, &shape)),
        }
    }
}

fn legend(m: &Model, pen: &mut Pen<'_>) {
    let mut l = Line::new();
    for k in top::legend(m.engine.as_ref(), m.selected(), m.link == Link::Up) {
        l = l.text(" ").bright(k.key).text(format!(" {} ", k.does));
    }
    pen.put(pen.area.height.saturating_sub(1), &l);
}

/// Draws the model.
pub fn view(m: &Model, frame: &mut Frame<'_>) {
    let area = frame.area();
    let mut pen = Pen {
        buf: frame.buffer_mut(),
        area,
        paint: Paint { color: m.color },
    };
    if let Some(logs) = &m.logs {
        crate::draw_logs::draw(m, logs, &mut pen);
        return;
    }
    let groups = m.groups();
    header(m, &mut pen);
    second(m, &groups, &mut pen);
    if area.height > ABOVE + 2 {
        table(m, &groups, &mut pen);
        legend(m, &mut pen);
    }
}
