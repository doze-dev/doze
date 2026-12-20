//! Drawing a model: the header, the line of counts (or the filter), the grouped table and the legend. Every word
//! is the view crate's; here they are placed, cut to the window and coloured. Nothing wraps.

use crate::model::{Link, Model};
use crate::paint::{Ink, Paint};
use crate::screens::Screen;
use doze_containers_client::control::VmPhase;
use doze_containers_view::text::{Mark, middle};
use doze_containers_view::top::{self, Column, Group, Key, Shape, TopRow};
use doze_containers_view::{Line, Tone};
use ratatui_core::buffer::Buffer;
use ratatui_core::layout::Rect;
use ratatui_core::style::{Color, Modifier, Style};
use ratatui_core::terminal::Frame;
use ratatui_core::text::{Line as Drawn, Span};

/// The rows above the table: the header, the counts, a blank line.
const ABOVE: u16 = 3;

/// One line of the screen being drawn.
pub(crate) struct Pen<'a> {
    pub(crate) buf: &'a mut Buffer,
    pub(crate) area: Rect,
    pub(crate) paint: Paint,
}

impl Pen<'_> {
    /// Writes `line` from column `x` of row `y`, in at most `width` columns.
    pub(crate) fn at(&mut self, x: u16, y: u16, width: u16, line: &Line) {
        if y < self.area.height && x < self.area.width {
            let drawn = self.paint.line(line);
            let width = width.min(self.area.width - x);
            self.buf
                .set_line(self.area.x + x, self.area.y + y, &drawn, width);
        }
    }

    /// Writes `text` from column `x` of row `y` in `style`, cut at the window's edge.
    pub(crate) fn text(&mut self, x: u16, y: u16, text: &str, style: Style) {
        if y < self.area.height && x < self.area.width {
            let room = usize::from(self.area.width - x);
            self.buf
                .set_stringn(self.area.x + x, self.area.y + y, text, room, style);
        }
    }

    /// Gives the cells of `r` the colours of `style`.
    pub(crate) fn tint(&mut self, r: Rect, style: Style) {
        let area = Rect::new(self.area.x + r.x, self.area.y + r.y, r.width, r.height)
            .intersection(self.area);
        self.buf.set_style(area, style);
    }

    /// The selected entry's ground over `r`, with a bar at its left. Words keep their colours; the plain and the
    /// quiet ones are made light enough to read on it, on a light theme too.
    pub(crate) fn band(&mut self, r: Rect) {
        let area = Rect::new(self.area.x + r.x, self.area.y + r.y, r.width, r.height)
            .intersection(self.area);
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                let Some(cell) = self.buf.cell_mut((x, y)) else {
                    continue;
                };
                if !self.paint.color {
                    cell.modifier |= Modifier::REVERSED;
                    continue;
                }
                cell.bg = Color::Indexed(237);
                if cell.fg == Color::Reset {
                    cell.fg = Color::Indexed(255);
                } else if Some(cell.fg) == self.paint.ink(Ink::Muted).fg {
                    cell.fg = Color::Indexed(250);
                }
            }
        }
        let bar = self.paint.ink(Ink::Accent).bg(Color::Indexed(237));
        if self.paint.color {
            for y in 0..r.height {
                self.text(r.x, r.y + y, "▌", bar);
            }
        }
    }

    /// Puts the product's name, which starts row `y`, on its pill.
    pub(crate) fn pill(&mut self, y: u16, line: &Line, program: &str) {
        if self.paint.color
            && y < self.area.height
            && line.plain().starts_with(&format!(" {program}"))
        {
            let width = u16::try_from(program.chars().count() + 2).unwrap_or(0);
            let pill = Rect::new(self.area.x, self.area.y + y, width.min(self.area.width), 1);
            self.buf.set_style(pill, self.paint.pill());
        }
    }

    /// The row of keys: each key stands out, what it does is quiet.
    pub(crate) fn put_keys(&mut self, y: u16, line: &Line) {
        if y >= self.area.height {
            return;
        }
        let spans: Vec<Span<'static>> = line
            .0
            .iter()
            .map(|s| {
                let style = if s.tone == Tone::Bright {
                    self.paint.key()
                } else {
                    self.paint.ink(Ink::Muted)
                };
                Span::styled(s.text.clone(), style)
            })
            .collect();
        self.buf.set_line(
            self.area.x,
            self.area.y + y,
            &Drawn::from(spans),
            self.area.width,
        );
    }

    /// Writes `line` on row `y`, cut at the window's edge.
    pub(crate) fn put(&mut self, y: u16, line: &Line) {
        if y < self.area.height {
            let drawn = self.paint.line(line);
            self.buf
                .set_line(self.area.x, self.area.y + y, &drawn, self.area.width);
        }
    }

    /// Writes `line` so that it ends one column before the window's right edge, if there is room after `used`.
    pub(crate) fn put_right_line(&mut self, y: u16, used: usize, line: &Line) {
        let width = usize::from(self.area.width);
        if y >= self.area.height || used + 2 + line.width() + 1 > width {
            return;
        }
        let x = u16::try_from(width - line.width() - 1).unwrap_or(0);
        let drawn = self.paint.line(line);
        self.buf.set_line(
            self.area.x + x,
            self.area.y + y,
            &drawn,
            self.area.width - x,
        );
    }

    /// Writes `line` on row `y` as the selected row: its words on a band the window's whole width.
    pub(crate) fn put_selected(&mut self, y: u16, line: &Line) {
        if y >= self.area.height {
            return;
        }
        let width = usize::from(self.area.width);
        self.put(y, &Line::of(pad(Line::of(line.plain()), width).plain()));
        let band = Rect::new(self.area.x, self.area.y + y, self.area.width, 1);
        self.buf.set_style(band, self.paint.selected());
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
    let mut left = match (&m.link, &m.engine) {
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
    let width = usize::from(pen.area.width);
    // A wake's parts (`· engine 221 ms, web 9 ms`) are the figures a narrow window gives up first: the whole wait
    // stays, and nothing is cut halfway or pushes the version off.
    let room = width.saturating_sub(version.chars().count() + 3);
    if m.woke.is_some() && left.width() > room && left.0.last().is_some_and(|s| s.tone == Tone::Dim)
    {
        left.0.pop();
    }
    pen.put(0, &left);
    pen.pill(0, &left, m.inv.program());
    pen.put_right(0, left.width(), Tone::Dim, version);
    // What the window cut off a failed engine's reason is not lost: it goes on, on the row under it.
    let cut: String = left.plain().chars().skip(width).collect();
    if m.vm() == Some(VmPhase::Failed) && !cut.is_empty() && !noticed(m) {
        pen.put(1, &Line::new().dim(format!(" …{cut}")));
    }
}

/// Whether the second row is taken by something typed or just said.
fn noticed(m: &Model) -> bool {
    m.go_to.is_some()
        || m.filter.typing
        || !m.filter.text.is_empty()
        || m.refused.is_some()
        || m.said.is_some()
}

/// The second row: the filter while there is one, else what the engine refused, else what a key did (`copied
/// db.containers.doze:5432`, how to connect), else the counts.
fn second(m: &Model, groups: &[Group], pen: &mut Pen<'_>) {
    if let Some(typed) = &m.go_to {
        pen.put(1, &top::shelf_view::go_to(typed));
        return;
    }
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
        (Link::Up, None) => match &m.said {
            Some((what, _)) => Line::of(" ").good(what.clone()),
            None => summary(m, usize::from(pen.area.width)),
        },
    };
    pen.put(1, &l);
}

/// The counts and what matters beside them; under a failed engine, the rest of its problem (storyboard tui-13).
/// In a window too narrow for all of it the disk goes first, then the memory: nothing wraps.
fn summary(m: &Model, width: usize) -> Line {
    if m.vm() == Some(VmPhase::Failed) {
        return m
            .engine
            .as_ref()
            .map(top::actions::trouble)
            .unwrap_or_default();
    }
    let said = |stats, disk| {
        top::summary(
            &m.containers,
            stats,
            m.engine.as_ref(),
            disk,
            (m.os, m.now_ms),
        )
    };
    match m.pulling() {
        Some(p) => top::summary(&m.containers, &[], None, None, (m.os, m.now_ms))
            .text("     ")
            .then(top::pull_line(&p.pull)),
        None => [
            said(&m.stats[..], m.disk.as_ref()),
            said(&m.stats[..], None),
            said(&[], None),
        ]
        .into_iter()
        .find(|l| l.width() <= width)
        .unwrap_or_else(|| said(&[], None)),
    }
}

fn titles(shape: &Shape) -> Line {
    let mut text = " ".repeat(top::MARGIN);
    for (column, width) in &shape.columns {
        text.push_str(&format!("{:<width$}", column.title()));
    }
    Line::new().dim(text.trim_end().to_owned())
}

fn row(r: &TopRow, shape: &Shape) -> Line {
    let mark = if r.row.mark != Mark::CROSS && r.dim() {
        Tone::Dim
    } else {
        r.row.mark.tone
    };
    let mut l = Line::of("   ").span(mark, r.row.mark.glyph).text(" ");
    for (column, width) in &shape.columns {
        let cell = r.cell(*column, shape.narrow);
        let room = width.saturating_sub(2);
        let cell = match column {
            Column::Name if cell.width() > room => cell
                .0
                .first()
                .map(|s| Line::new().span(s.tone, middle(&s.text, room)))
                .unwrap_or_default(),
            _ => cell.cut(room),
        };
        l = l.then(pad(cell, *width));
    }
    l
}

/// What stands on one row of the table.
enum Entry<'a> {
    Heading(&'a str),
    Row(&'a TopRow),
}

fn table(m: &Model, groups: &[Group], pen: &mut Pen<'_>) {
    if groups.is_empty() {
        // Nothing to say until the engine has been heard.
        if m.link == Link::Up && m.engine.is_some() {
            for (n, line) in top::no_rows(m.containers.len(), &m.inv).iter().enumerate() {
                pen.put(ABOVE + u16::try_from(n).unwrap_or(0), line);
            }
        }
        return;
    }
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
                pen.put_selected(y, &row(r, &shape));
            }
            Entry::Row(r) => pen.put(y, &row(r, &shape)),
        }
    }
    let rows = |e: &[Entry<'_>]| e.iter().filter(|e| matches!(e, Entry::Row(_))).count();
    let above = rows(entries.get(..first).unwrap_or_default());
    let below = rows(entries.get(first + room..).unwrap_or_default());
    let said: Vec<String> = [(above, "↑"), (below, "↓")]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, way)| format!("{way} {n} more"))
        .collect();
    if !said.is_empty() {
        let y = ABOVE + 1 + u16::try_from(room).unwrap_or(0);
        pen.put(y, &Line::new().dim(format!("   {}", said.join("   "))));
    }
}

/// The keys as one line. In a window too narrow for all of them, the ones a person finds without being told go
/// first ([`top::LEGEND_GIVES_UP`]), then the last before `q quit`, which always stays whole; nothing wraps.
pub(crate) fn keys_line(keys: &[Key], width: usize) -> Line {
    let line = |keys: &[&Key]| {
        let mut l = Line::new();
        for k in keys {
            l = l.text(" ").bright(k.key).text(format!(" {} ", k.does));
        }
        l
    };
    let mut shown: Vec<&Key> = keys.iter().collect();
    for gone in top::LEGEND_GIVES_UP {
        if line(&shown).width() <= width + 1 {
            break;
        }
        shown.retain(|k| k.key != gone);
    }
    // Still too wide: the keys before the last go from the end, so the way out is never cut.
    while line(&shown).width() > width + 1 && shown.len() > 1 {
        let at = shown.len().saturating_sub(2);
        shown.remove(at);
    }
    line(&shown)
}

fn legend(m: &Model, pen: &mut Pen<'_>) {
    let exited = top::actions::exited(&m.containers).len();
    let answering = m.link == Link::Up;
    let mut keys = top::legend(
        m.engine.as_ref(),
        m.selected(),
        answering,
        exited,
        m.fronted,
    );
    if m.pulling().is_some() {
        keys.insert(keys.len().saturating_sub(1), top::pull_key(m.pull_open));
    }
    if crate::draw_home::fits(pen.area) {
        let search = Key {
            key: "^k",
            does: "do anything".to_owned(),
        };
        let at = keys.iter().position(|k| k.key == "?").unwrap_or(keys.len());
        keys.insert(at, search);
    }
    crate::draw_screens::foot(m, &keys, pen);
}

/// The layers of the pull on screen, in place of the table (storyboard tui-11).
fn layers(pull: &doze_containers_view::pull::Pull, pen: &mut Pen<'_>) {
    let room = usize::from(pen.area.height.saturating_sub(ABOVE + 2));
    for (n, layer) in pull.layers().iter().take(room).enumerate() {
        let y = ABOVE + u16::try_from(n).unwrap_or(u16::MAX - ABOVE);
        pen.put(y, &top::pull_layer(layer));
    }
}

/// Draws the model.
pub fn view(m: &Model, frame: &mut Frame<'_>) {
    let area = frame.area();
    let mut pen = Pen {
        buf: frame.buffer_mut(),
        area,
        paint: Paint { color: m.color },
    };
    if m.sheet {
        crate::draw_screens::sheet(m, &mut pen);
        return;
    }
    if let Some(logs) = &m.logs {
        crate::draw_logs::draw(m, logs, &mut pen);
        return;
    }
    if m.screen != Screen::Containers {
        crate::draw_screens::draw(m, &mut pen);
        return;
    }
    let groups = m.groups();
    header(m, &mut pen);
    second(m, &groups, &mut pen);
    if area.height > ABOVE + 2 {
        match m.pulling().filter(|_| m.pull_open) {
            Some(p) => layers(&p.pull, &mut pen),
            None if crate::draw_home::fits(area) && !groups.is_empty() => {
                crate::draw_home::draw(m, &groups, &mut pen);
            }
            None => table(m, &groups, &mut pen),
        }
        legend(m, &mut pen);
        if let Some(open) = &m.palette {
            crate::draw_palette::draw(m, open, &mut pen);
        }
    }
}
