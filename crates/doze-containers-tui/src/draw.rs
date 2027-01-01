//! Drawing a model: the header, the line of counts (or the filter), the grouped table and the legend. Every word
//! is the view crate's; here they are placed, cut to the window and coloured. Nothing wraps.

use crate::model::{Link, Model};
use crate::paint::{Ink, Paint};
use crate::screens::Screen;
use doze_containers_client::control::{ContainerPhase, VmPhase};
use doze_containers_view::text::{Mark, middle};
use doze_containers_view::top::{self, Column, Group, Key, Shape, Sort, TopRow};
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
            // A line too long for the window says that it is.
            let drawn = self
                .paint
                .line(&line.clone().cut(usize::from(self.area.width)));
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
        (Link::Up, None) => top::reading(&m.inv),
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

/// Said on every screen while the engine does not answer.
pub(crate) fn silent(m: &Model) -> Option<Line> {
    let ms = m.silent_ms()?;
    Some(top::silent(ms, m.engine.is_some()))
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
        let mut l = Line::of(" ")
            .bright("/")
            .span(Tone::Warn, m.filter.text.clone())
            .bright(cursor);
        // What a key did or the engine refused is said after it: a filter must not make either silent.
        l = match (&m.refused, silent(m), &m.said) {
            (Some((why, _)), _, _) => l.text("   ").span(Tone::Bad, why.clone()),
            (None, Some(silent), _) => l.text("  ").then(silent),
            (None, None, Some((what, _))) => l.text("   ").good(what.clone()),
            (None, None, None) => l,
        };
        pen.put(1, &l);
        let shown: usize = groups.iter().map(|g| g.rows.len()).sum();
        let count = top::filter_count(shown, m.containers.len());
        pen.put_right(1, l.width(), Tone::Text, &count);
        return;
    }
    let l = match (&m.link, &m.refused) {
        // What a key was just told stands for its few seconds, then what to do comes back.
        (_, Some((why, _))) => Line::of(" ").span(Tone::Bad, why.clone()),
        (Link::Down(why), None) => top::not_answering(why, &m.inv).1,
        (Link::Up, None) => match (silent(m), &m.said) {
            (Some(silent), _) => silent,
            (None, Some((what, _))) => Line::of(" ").good(what.clone()),
            (None, None) => summary(m, usize::from(pen.area.width)),
        },
    };
    pen.put(1, &l);
}

/// The counts and what matters beside them; under a failed engine, the rest of its problem.
/// In a window too narrow for all of it the disk goes first, then the memory: nothing wraps.
fn summary(m: &Model, width: usize) -> Line {
    // None is counted before the engine has said which there are.
    if m.engine.is_none() {
        return Line::new();
    }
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

fn titles(shape: &Shape, sort: Sort) -> Line {
    let mut text = " ".repeat(top::MARGIN);
    for (column, width) in &shape.columns {
        let mut title = column.title().to_owned();
        if sort != Sort::default() && sort.by == *column {
            title.push(if sort.reversed { '▴' } else { '▾' });
        }
        text.push_str(&format!("{title:<width$}"));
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

/// Asleep and waking in their own colours, on the mark and the state word: the colours they have in the panes of
/// the home screen, so a state is one colour wherever it is listed.
fn rest_tint(m: &Model, r: &TopRow, shape: &Shape, y: u16, pen: &mut Pen<'_>) {
    let phase = m.containers.iter().find(|c| c.id == r.id).map(|c| c.phase);
    let ink = match phase {
        Some(ContainerPhase::Asleep | ContainerPhase::Dozing) => crate::paint::Ink::Asleep,
        Some(ContainerPhase::Waking) => crate::paint::Ink::Waking,
        _ => return,
    };
    let style = pen.paint.ink(ink);
    pen.tint(Rect::new(3, y, 1, 1), style);
    let mut x = top::MARGIN;
    for (column, width) in &shape.columns {
        if *column == Column::State {
            let at = u16::try_from(x).unwrap_or(u16::MAX);
            let wide = u16::try_from(r.row.state.chars().count()).unwrap_or(0);
            pen.tint(Rect::new(at, y, wide, 1), style);
        }
        x += width;
    }
}

/// Whether the window on screen has `column` with its title, which then says that the rows are in its order.
pub(crate) fn titled(m: &Model, column: Column) -> bool {
    let Some((width, height)) = m.size else {
        return true;
    };
    !crate::draw_home::fits(Rect::new(0, 0, width, height))
        && top::shape(&m.groups(), usize::from(width))
            .columns
            .iter()
            .any(|(c, _)| *c == column)
}

/// What stands on one row of the table.
enum Entry<'a> {
    Heading(&'a Group),
    Row(&'a TopRow),
}

/// The heading of the group the row at `first` is in, when that row's heading has scrolled off.
fn heading_over<'a>(entries: &[Entry<'a>], first: usize) -> Option<&'a Group> {
    if !matches!(entries.get(first), Some(Entry::Row(_))) {
        return None;
    }
    entries.get(..first)?.iter().rev().find_map(|e| match e {
        Entry::Heading(h) => Some(*h),
        Entry::Row(_) => None,
    })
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
    pen.put(ABOVE, &titles(&shape, m.sort));
    let entries: Vec<Entry<'_>> = groups
        .iter()
        .flat_map(|g| std::iter::once(Entry::Heading(g)).chain(g.rows.iter().map(Entry::Row)))
        .collect();
    // The rows between the titles and the legend (with a blank line above it); the selection is kept in sight.
    let room = usize::from(pen.area.height.saturating_sub(ABOVE + 3));
    let on_heading = |g: &Group| m.on_group.as_ref() == Some(&g.kind);
    let selected = |e: &Entry<'_>| match e {
        Entry::Heading(g) => on_heading(g),
        Entry::Row(r) => m.on_group.is_none() && Some(&r.id) == m.selected.as_ref(),
    };
    let at = entries.iter().position(selected).unwrap_or(0);
    let first = (at + 1).saturating_sub(room);
    let pinned = heading_over(&entries, first).filter(|_| at > first);
    for (n, entry) in entries.iter().skip(first).take(room).enumerate() {
        let y = ABOVE + 1 + u16::try_from(n).unwrap_or(u16::MAX - ABOVE - 1);
        let entry = match pinned {
            Some(heading) if n == 0 => &Entry::Heading(heading),
            _ => entry,
        };
        match entry {
            Entry::Heading(g) if on_heading(g) => {
                pen.put_selected(y, &Line::of(format!(" {}", g.heading)));
            }
            Entry::Heading(g) => pen.put(y, &Line::new().dim(format!(" {}", g.heading))),
            Entry::Row(r) if selected(entry) => {
                pen.put_selected(y, &row(r, &shape));
            }
            Entry::Row(r) => {
                pen.put(y, &row(r, &shape));
                rest_tint(m, r, &shape, y, pen);
            }
        }
    }
    let rows = |e: &[Entry<'_>]| e.iter().filter(|e| matches!(e, Entry::Row(_))).count();
    let above = rows(entries.get(..first).unwrap_or_default()) + usize::from(pinned.is_some());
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
    // Still too wide: the keys before the last go from the end, so the way out is never cut, and `?`, which shows
    // every key, goes only when there is nothing else to give.
    while line(&shown).width() > width + 1 && shown.len() > 1 {
        let before = shown.len() - 1;
        let at = shown
            .iter()
            .take(before)
            .rposition(|k| k.key != "?")
            .unwrap_or(before - 1);
        shown.remove(at);
    }
    line(&shown)
}

fn legend(m: &Model, pen: &mut Pen<'_>) {
    // What `X` would clear: the exited ones on screen.
    let shown = m.shown();
    let exited = m
        .containers
        .iter()
        .filter(|c| top::actions::can_clear(c) && shown.contains(&c.id))
        .count();
    let answering = m.link == Link::Up;
    let mut keys = match &m.on_group {
        Some(kind) => crate::draw_stack::heading_keys(m, kind),
        None => top::legend(m.engine.as_ref(), m.selected(), answering, exited, m.here),
    };
    if m.pulling().is_some() {
        keys.insert(keys.len().saturating_sub(1), top::pull_key(m.pull_open));
    }
    crate::draw_screens::foot(m, &keys, pen);
}

/// The layers of the pull on screen, in place of the table.
fn layers(pull: &doze_containers_view::pull::Pull, pen: &mut Pen<'_>) {
    let room = usize::from(pen.area.height.saturating_sub(ABOVE + 2));
    for (n, layer) in pull.layers().iter().take(room).enumerate() {
        let y = ABOVE + u16::try_from(n).unwrap_or(u16::MAX - ABOVE);
        pen.put(y, &top::pull_layer(layer));
    }
}

/// What was refused, or why nothing answers, when its row cannot hold it: all of it, in a box above the keys.
fn whole_refusal(m: &Model, pen: &mut Pen<'_>) {
    const MOST: usize = 6;
    let (width, height) = (pen.area.width, pen.area.height);
    // Not for a lost engine: that stays on screen, and the box would stand over the list for as long.
    let (Link::Up, Some((why, _))) = (&m.link, &m.refused) else {
        return;
    };
    // The row says it after one blank.
    if why.chars().count() < usize::from(width) || width < 40 || height < 12 {
        return;
    }
    let room = usize::from(width - 6);
    let lines: Vec<String> = Line::of(why.clone())
        .wrap(room)
        .iter()
        .flat_map(|l| crate::draw_screens::folded(l.plain().trim_end(), room))
        .collect();
    let shown = lines.len().min(MOST);
    let tall = u16::try_from(shown).unwrap_or(1) + 2;
    let r = Rect::new(1, height.saturating_sub(tall + 2), width - 2, tall);
    for y in r.y..r.y + r.height {
        pen.text(r.x, y, &" ".repeat(usize::from(r.width)), Style::reset());
    }
    let edge = pen.paint.ink(Ink::Fail);
    let title = Line::new().span(Tone::Bad, "In full");
    let none = Line::new();
    crate::draw_panel::frame(pen, r, &title, &none, &none, edge);
    for (n, line) in lines.into_iter().take(shown).enumerate() {
        let y = r.y + 1 + u16::try_from(n).unwrap_or(0);
        pen.at(r.x + 2, y, r.width - 4, &Line::of(line));
    }
}

/// The view on screen, without what may stand over it.
fn main_view(m: &Model, pen: &mut Pen<'_>) {
    if let Some(logs) = &m.logs {
        crate::draw_logs::draw(m, logs, pen);
        return;
    }
    if m.screen != Screen::Containers {
        crate::draw_screens::draw(m, pen);
        return;
    }
    let groups = m.groups();
    header(m, pen);
    second(m, &groups, pen);
    if pen.area.height > ABOVE + 2 {
        match m.pulling().filter(|_| m.pull_open) {
            Some(p) => layers(&p.pull, pen),
            None if crate::draw_home::fits(pen.area) && !groups.is_empty() => {
                crate::draw_home::draw(m, &groups, pen);
            }
            None => table(m, &groups, pen),
        }
        legend(m, pen);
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
    if let Some(down) = m.sheet {
        crate::sheet::draw(m, down, &mut pen);
    } else {
        whole(m, &mut pen);
    }
    if m.leaving {
        crate::leave::draw(m, &mut pen);
    }
}

/// The view and what stands over it.
fn whole(m: &Model, pen: &mut Pen<'_>) {
    let area = pen.area;
    main_view(m, pen);
    if (matches!(m.link, Link::Down(_)) || m.silent_ms().is_some()) && area.height > 3 {
        // What is on screen is as the engine last said it, and may no longer be so: it is drawn quietly, under
        // the header that says nothing answers.
        let stale = Rect::new(0, 2, area.width, area.height - 3);
        let quiet = pen.paint.ink(Ink::Muted).add_modifier(Modifier::DIM);
        pen.tint(stale, quiet);
    }
    whole_refusal(m, pen);
    if let Some(open) = &m.palette {
        crate::draw_palette::draw(m, open, pen);
    }
}
