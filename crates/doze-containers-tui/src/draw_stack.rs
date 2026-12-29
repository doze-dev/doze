//! Drawing a group's screen: its services, its file and the log of all of them. A wide and tall window shows the
//! three at once, the services and the file side by side over the log. A smaller one has no room for that: the
//! file gives way first (`f` shows it alone), and in a window too short for two parts the log does too (`l` shows
//! it alone). The services are always a key away, and nothing wraps.

use crate::draw::Pen;
use crate::draw_panel::frame;
use crate::draw_screens::{foot, head, notice};
use crate::model::{Link, Model};
use crate::paint::Ink;
use crate::stack::{FileBody, Stack};
use doze_containers_view::container::GroupKind;
use doze_containers_view::logs as log_words;
use doze_containers_view::text::middle;
use doze_containers_view::top::stack::{self as words, Offers, Part};
use doze_containers_view::top::{Column, Key, TopRow};
use doze_containers_view::{Line, Tone};
use ratatui_core::layout::Rect;

/// The rows above the parts: where the person is, and what was just said.
const ABOVE: u16 = 2;
/// The fewest rows the merged log is shown in under the services.
const LOGS_LEAST: u16 = 4;

/// Where each part's lines are drawn in a window; `None` for a part that has given way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Layout {
    /// Each part stands in a frame, with its name in the frame's edge; otherwise under a heading of one row.
    pub(crate) framed: bool,
    pub(crate) services: Option<Rect>,
    pub(crate) file: Option<Rect>,
    pub(crate) logs: Option<Rect>,
}

/// The layout of a group of `members` services in `window`, the keys acting on `focus`.
pub(crate) fn layout(window: Rect, focus: Part, members: usize) -> Layout {
    let (w, h) = (window.width, window.height);
    let members = u16::try_from(members).unwrap_or(u16::MAX);
    if crate::draw_home::fits(window) {
        // The row above the keys stays free: a question stands there.
        let rows = h - ABOVE - 2;
        // The services and the file have a third of the rows, more for a group of many, never more than half.
        let top = members.saturating_add(3).clamp(rows / 3, rows / 2);
        let left = (w / 100 * 45 + w % 100 * 45 / 100).clamp(50, 72);
        let inside = |x: u16, y: u16, wide: u16, tall: u16| {
            Rect::new(x + 2, y + 1, wide.saturating_sub(4), tall.saturating_sub(2))
        };
        return Layout {
            framed: true,
            services: Some(inside(1, ABOVE, left, top)),
            file: Some(inside(left + 2, ABOVE, w.saturating_sub(left + 3), top)),
            logs: Some(inside(1, ABOVE + top, w - 2, rows - top)),
        };
    }
    // Under its heading, each part has the rows from `y` down to the keys.
    let rows = h.saturating_sub(ABOVE + 1);
    let under = |y: u16, tall: u16| Some(Rect::new(0, y + 1, w, tall.saturating_sub(1)));
    let alone = under(ABOVE, rows);
    let none = Layout {
        framed: false,
        services: None,
        file: None,
        logs: None,
    };
    match focus {
        Part::File => Layout {
            file: alone,
            ..none
        },
        Part::Logs => Layout {
            logs: alone,
            ..none
        },
        // The services' heading and titles, then a row each.
        Part::Services if rows >= LOGS_LEAST + 4 => {
            let tall = members.saturating_add(2).min(rows - LOGS_LEAST);
            Layout {
                services: under(ABOVE, tall),
                logs: under(ABOVE + tall, rows - tall),
                ..none
            }
        }
        Part::Services => Layout {
            services: alone,
            ..none
        },
    }
}

/// A pen for the rows of `r`.
fn within<'b>(pen: &'b mut Pen<'_>, r: Rect) -> Pen<'b> {
    let area = Rect::new(pen.area.x + r.x, pen.area.y + r.y, r.width, r.height);
    Pen {
        area: area.intersection(pen.area),
        buf: &mut *pen.buf,
        paint: pen.paint,
    }
}

/// A part's name with what is said of it: in its frame's edges, or as the heading over it.
fn titled(
    pen: &mut Pen<'_>,
    l: &Layout,
    r: Rect,
    focused: bool,
    (name, right, note): (&str, &str, &str),
) {
    let title = if focused {
        Line::new().bright(name)
    } else {
        Line::new().dim(name)
    };
    if l.framed {
        let ink = if focused { Ink::Accent } else { Ink::Line };
        let edge = pen.paint.ink(ink);
        let outer = Rect::new(r.x - 2, r.y - 1, r.width + 4, r.height + 2);
        let right = Line::new().dim(right);
        frame(pen, outer, &title, &right, &Line::new().dim(note), edge);
        return;
    }
    let y = r.y.saturating_sub(1);
    let room = usize::from(pen.area.width).saturating_sub(name.chars().count() + 4);
    let said: Vec<&str> = [right, note]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    let said = middle(&said.join(" · "), room);
    pen.put(y, &Line::of(" ").then(title).dim(format!("  {said}")));
}

/// The widths of the service, state, memory and address columns in `width` columns, the first three with the
/// gap after them. A narrow part gives up the address, then cuts a long service's name, then gives up the memory
/// (a width of 0 is a column not shown).
fn columns(rows: &[(String, &TopRow)], width: usize) -> (usize, usize, usize, usize) {
    // The least a long name is cut to before the memory goes.
    const SHORT: usize = 16;
    let longest = rows.iter().map(|(name, _)| name.chars().count()).max();
    let name = longest.unwrap_or(0).clamp(8, 24) + 2;
    let (state, mem, address) = (13, 10, 10);
    let left = width.saturating_sub(3 + name + state + mem);
    if left >= address {
        (name, state, mem, left)
    } else if width >= 3 + SHORT + state + mem {
        (name.min(width - 3 - state - mem), state, mem, 0)
    } else if width >= 3 + name + state {
        (name, state, 0, 0)
    } else {
        (width.saturating_sub(3 + state).max(6), state, 0, 0)
    }
}

/// The titles over the services, for the columns there are.
fn titles((named, state, mem, address): (usize, usize, usize, usize)) -> String {
    let [service, state_title, mem_title, address_title] = words::TITLES;
    let mut titles = format!("   {service:<named$}{state_title:<state$}");
    if mem > 0 {
        titles.push_str(&format!("{mem_title:<mem$}"));
    }
    if address > 0 {
        titles.push_str(address_title);
    }
    titles.trim_end().to_owned()
}

/// One service: its mark and name, how it stands, what it holds and where it is reached, in the list's words.
fn service_row(name: &str, r: &TopRow, cols: (usize, usize, usize, usize)) -> Line {
    let (named, state, mem, address) = cols;
    let mark = if r.dim() { Tone::Dim } else { r.row.mark.tone };
    let pad = |l: Line, wide: usize| {
        let fill = wide.saturating_sub(l.width());
        l.text(" ".repeat(fill))
    };
    let shown = middle(name, named.saturating_sub(2));
    let mut l = Line::of(" ").span(mark, r.row.mark.glyph).text(" ");
    l = l.then(pad(Line::of(shown), named));
    l = l.then(pad(r.cell(Column::State, false).cut(state - 1), state));
    if mem > 0 {
        l = l.then(pad(r.cell(Column::Mem, false), mem));
    }
    if address > 0 {
        l = l.then(r.cell(Column::Address, address < 24).cut(address));
    }
    l
}

fn services(m: &Model, s: &Stack, l: &Layout, pen: &mut Pen<'_>) {
    let Some(r) = l.services else { return };
    let rows = crate::stack::rows(m, &s.kind);
    let members = crate::stack::members(m, &s.kind);
    let named: Vec<(String, &TopRow)> = rows
        .iter()
        .map(|row| {
            let member = members.iter().find(|c| c.id == row.id);
            let name = member.map_or_else(|| row.row.name.clone(), |c| words::service(c));
            (name, row)
        })
        .collect();
    let focused = s.focus == Part::Services;
    let count = named.len().to_string();
    titled(pen, l, r, focused, (words::SERVICES, &count, ""));
    let mut pen = within(pen, r);
    let width = usize::from(r.width);
    let cols = columns(&named, width);
    pen.put(0, &Line::new().dim(titles(cols)).cut(width));
    let mut room = usize::from(r.height.saturating_sub(1));
    if named.len() > room {
        room = room.saturating_sub(1);
    }
    let first = (s.row + 1).saturating_sub(room);
    for (n, (name, row)) in named.iter().enumerate().skip(first).take(room) {
        let y = 1 + u16::try_from(n - first).unwrap_or(u16::MAX - 1);
        let line = service_row(name, row, cols).cut(width);
        if n == s.row && focused {
            pen.put_selected(y, &line);
        } else {
            pen.put(y, &line);
        }
    }
    let below = named.len().saturating_sub(first + room);
    let more = doze_containers_view::top::search::more(first, below);
    if !more.is_empty() {
        let y = 1 + u16::try_from(room).unwrap_or(0);
        pen.put(y, &Line::new().dim(format!("   {more}")));
    }
}

fn file(m: &Model, s: &Stack, l: &Layout, pen: &mut Pen<'_>) {
    let Some(r) = l.file else { return };
    let focused = s.focus == Part::File;
    let path = s.files.get(s.file_at);
    let at = (s.file_at, s.files.len());
    let heading = path.map(|p| words::file_heading(p, m.home.as_deref(), at));
    let (name, shown) = heading.unwrap_or_else(|| (words::FILE.to_owned(), String::new()));
    titled(pen, l, r, focused, (&name, &shown, ""));
    let mut pen = within(pen, r);
    let width = usize::from(r.width).saturating_sub(1);
    match &s.file {
        FileBody::Reading => pen.put(0, &Line::new().dim(" reading…")),
        FileBody::Said(lines) => {
            let rows = lines.iter().flat_map(|line| {
                if line.is_empty() {
                    vec![Line::new()]
                } else {
                    crate::draw_screens::whole(line, width)
                }
            });
            for (n, row) in rows.take(usize::from(r.height)).enumerate() {
                let y = u16::try_from(n).unwrap_or(u16::MAX);
                pen.put(y, &Line::of(" ").then(row));
            }
        }
        FileBody::Text(lines) => {
            let rows = crate::stack::files_rows(lines.len(), usize::from(r.height));
            let down = s.file_down.min(lines.len().saturating_sub(rows));
            for (n, line) in lines.iter().skip(down).take(rows).enumerate() {
                let y = u16::try_from(n).unwrap_or(u16::MAX);
                pen.put(y, &Line::of(format!(" {line}")).cut(width));
            }
            let below = lines.len().saturating_sub(down + rows);
            if down + below > 0 {
                let more: Vec<String> = [(down, "above"), (below, "below")]
                    .iter()
                    .filter(|(n, _)| *n > 0)
                    .map(|(n, way)| format!("{n} {way}"))
                    .collect();
                let scroll = if focused {
                    " · j k scroll"
                } else {
                    " · f to scroll"
                };
                let note = format!(" … {}{scroll}", more.join(", "));
                pen.put(
                    u16::try_from(rows).unwrap_or(0),
                    &Line::new().dim(note).cut(width),
                );
            }
        }
    }
}

fn logs(m: &Model, s: &Stack, l: &Layout, pen: &mut Pen<'_>) {
    let Some(r) = l.logs else { return };
    let focused = s.focus == Part::Logs;
    let found = (!s.logs.search.text.is_empty()).then(|| s.logs.found().len());
    let kept = s.logs.lines.len();
    // What leaves the panel's edge room for its name.
    let room = usize::from(r.width).saturating_sub(12);
    let state = match (s.logs.following, s.logs.came) {
        (false, 1..) => {
            let below = s.logs.came - s.logs.missed;
            let said = log_words::paused(s.logs.came, below, kept, found);
            let fits = said.iter().find(|s| s.chars().count() <= room);
            fits.or(said.last()).cloned().unwrap_or_default()
        }
        _ => {
            let state = words::log_state(s.logs.following, kept, found);
            let fast = state.clone() + &log_words::too_fast(s.logs.skipped);
            Some(fast)
                .filter(|s| s.chars().count() <= room)
                .filter(|_| s.logs.skipped > 0)
                .unwrap_or(state)
        }
    };
    let quiet = words::quiet(&crate::stack::quiet(m, s)).unwrap_or_default();
    titled(pen, l, r, focused, (words::LOGS, &state, &quiet));
    let mut pen = within(pen, r);
    let shown = s.logs.shown();
    if shown.is_empty() {
        let said = if s.logs.search.text.is_empty() {
            words::READING_WAKES_NOTHING
        } else {
            "nothing matches"
        };
        pen.put(0, &Line::new().dim(format!(" {said}")));
        return;
    }
    let room = (
        usize::from(r.height),
        usize::from(r.width.saturating_sub(2)),
    );
    let (rows, cursor) = crate::draw_logs::window(m, &s.logs, &shown, room);
    let mut y = 0;
    for (line, marked) in &rows {
        pen.put(y, line);
        if *marked {
            pen.band(Rect::new(0, y, r.width, 1));
        }
        y += 1;
    }
    if cursor && focused && y < r.height {
        pen.put(y, &Line::of(" ").bright("▏"));
    }
}

/// The keys under the services or the file, from what the group's members would let them do.
fn part_keys(m: &Model, s: &Stack) -> Vec<Key> {
    let members = crate::stack::members(m, &s.kind);
    let (sleeps, _) = words::to_sleep(&members, m.here);
    let failed = m.vm() == Some(doze_containers_client::control::VmPhase::Failed);
    let offers = Offers {
        up: words::up(&members)
            .map(|(word, _)| word)
            .filter(|_| !failed),
        sleep: !sleeps.is_empty(),
        stop: words::any_on(&members).then(|| words::stop_word(&s.kind)),
        files: s.files.len(),
        answering: m.link == Link::Up,
    };
    words::legend(s.focus, &offers)
}

/// The screen of a group whose containers have all gone.
fn gone(m: &Model, kind: &GroupKind, pen: &mut Pen<'_>) {
    head(m, &[kind.label()], &Line::new(), pen);
    notice(m, None, pen);
    pen.put(2, &Line::of(format!(" {}", words::GONE)));
    let keys = [Key {
        key: "esc",
        does: "back".to_owned(),
    }];
    foot(m, &keys, pen);
}

/// Draws the group's screen.
pub(crate) fn draw(m: &Model, kind: &GroupKind, pen: &mut Pen<'_>) {
    let members = crate::stack::members(m, kind);
    let Some(s) = m.stack.as_ref().filter(|_| !members.is_empty()) else {
        gone(m, kind, pen);
        return;
    };
    let tag = kind.tag().unwrap_or_else(|| kind.label().to_owned());
    let room = usize::from(pen.area.width).saturating_sub(34).max(16);
    let right = Line::of(words::summary(&members));
    head(m, &[&middle(&tag, room)], &right, pen);
    notice(m, None, pen);
    let window = Rect::new(0, 0, pen.area.width, pen.area.height);
    let l = layout(window, s.focus, members.len());
    services(m, s, &l, pen);
    file(m, s, &l, pen);
    logs(m, s, &l, pen);
    if s.focus == Part::Logs && m.ask.is_none() {
        // A log's own keys, with what is searched for in front of them.
        crate::draw_logs::legend(&s.logs, pen);
        return;
    }
    foot(m, &part_keys(m, s), pen);
}

/// What the panel beside the list says of the group whose heading is selected: what it is, its file, its services
/// as the list words them, and what ⏎ opens.
pub(crate) fn beside(m: &Model, kind: &GroupKind, r: Rect, pen: &mut Pen<'_>) {
    if r.width < 30 {
        return;
    }
    let members = crate::stack::members(m, kind);
    let rows = crate::stack::rows(m, kind);
    let edge = pen.paint.ink(Ink::Line);
    let title = Line::new().bright(middle(
        kind.label(),
        usize::from(r.width).saturating_sub(24),
    ));
    let right = Line::new().dim(words::summary(&members));
    frame(pen, r, &title, &right, &Line::new(), edge);
    let inside = Rect::new(r.x + 2, r.y + 1, r.width - 4, r.height.saturating_sub(2));
    let width = usize::from(inside.width);
    let mut lines = vec![Line::new().dim(words::about(kind, members.len()))];
    if let words::Source::Compose(files) = words::source(kind, &members) {
        let shown = files
            .first()
            .map(|p| words::file_heading(p, m.home.as_deref(), (0, files.len())).1);
        lines.extend(shown.map(|path| Line::new().cool(middle(&path, width))));
    }
    lines.push(Line::new());
    let named: Vec<(String, &TopRow)> = rows
        .iter()
        .map(|row| {
            let member = members.iter().find(|c| c.id == row.id);
            (
                member.map_or_else(|| row.row.name.clone(), |c| words::service(c)),
                row,
            )
        })
        .collect();
    let cols = columns(&named, width);
    // The last two rows are for what ⏎ does; what does not fit above them is counted.
    let room = usize::from(inside.height).saturating_sub(lines.len() + 2);
    let fits = if named.len() > room {
        room.saturating_sub(1)
    } else {
        room
    };
    for (name, row) in named.iter().take(fits) {
        lines.push(service_row(name, row, cols).cut(width));
    }
    if named.len() > fits {
        lines.push(Line::new().dim(format!("   and {} more", named.len() - fits)));
    }
    lines.push(Line::new());
    lines.push(Line::new().dim(words::OPENS).cut(width));
    let mut pen = within(pen, inside);
    for (n, line) in lines.iter().take(usize::from(inside.height)).enumerate() {
        pen.put(u16::try_from(n).unwrap_or(u16::MAX), line);
    }
}

/// The keys of the list while a group's heading is selected.
pub(crate) fn heading_keys(m: &Model, kind: &GroupKind) -> Vec<Key> {
    let mut keys = words::heading_legend(kind);
    if m.engine_sleeps() {
        let does = "wake the engine".to_owned();
        keys.insert(1, Key { key: "w", does });
    }
    keys
}
