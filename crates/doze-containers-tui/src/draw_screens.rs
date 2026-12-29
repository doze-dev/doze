//! Drawing the screens beside the table of containers: the first
//! line says where the person is and what is there, the second what was typed or just happened, the last the keys
//! or the question that stands. Every word is the view crate's.

use crate::draw::{Pen, keys_line};
use crate::draw_panel;
use crate::model::Model;
use crate::paint::Ink;
use crate::screens::{Ask, Screen};
use doze_containers_view::Container;
use doze_containers_view::logs::crumbs;
use doze_containers_view::machine;
use doze_containers_view::page::About;
use doze_containers_view::text::middle;
use doze_containers_view::top::details::{self, Pane};
use doze_containers_view::top::shelf_view::{self, Table, View};
use doze_containers_view::top::{self, Key, disk_view};
use doze_containers_view::{Line, Tone, disk, engine, shelf, wake};
use ratatui_core::layout::Rect;
use ratatui_core::text::Span;

/// The rows above a screen's body: where the person is, and what was typed or said.
const ABOVE: u16 = 2;

/// The second row: the `:` line while it is typed, else what the engine refused, else what a key did, else the
/// table's filter.
pub(crate) fn notice(m: &Model, shown: Option<(usize, usize)>, pen: &mut Pen<'_>) {
    let filter = &m.shelf.filter;
    // What is said takes the row whole: the line under the head may be a long one.
    let filtering = shown.is_some() && (filter.typing || !filter.text.is_empty());
    if m.go_to.is_some() || m.refused.is_some() || m.said.is_some() || filtering {
        pen.put(1, &Line::of(" ".repeat(usize::from(pen.area.width))));
    }
    let l = if let Some(typed) = &m.go_to {
        shelf_view::go_to(typed)
    } else if let Some((why, _)) = &m.refused {
        Line::of(" ").span(Tone::Bad, why.clone())
    } else if let Some((what, _)) = &m.said {
        Line::of(" ").good(what.clone())
    } else if let (true, Some((shown, of))) = (filter.typing || !filter.text.is_empty(), shown) {
        let cursor = if filter.typing { "▏" } else { "" };
        let l = Line::of(" ")
            .bright("/")
            .span(Tone::Warn, filter.text.clone())
            .bright(cursor);
        pen.put_right(1, l.width(), Tone::Text, &top::filter_count(shown, of));
        l
    } else {
        return;
    };
    pen.put(1, &l);
}

/// The last row: the question that stands, or the keys.
pub(crate) fn foot(m: &Model, keys: &[Key], pen: &mut Pen<'_>) {
    let last = pen.area.height.saturating_sub(1);
    let wakes = m.engine_sleeps();
    let asked = match &m.ask {
        Some(
            Ask::Container { .. }
            | Ask::Sure { .. }
            | Ask::ClearExited { .. }
            | Ask::SleepEngine
            | Ask::StopAll { .. },
        ) => {
            // The question stands on the rows above its keys.
            let (asked, keys) = crate::actions::question(m).unwrap_or_default();
            vec![asked, keys]
        }
        Some(Ask::Image { name, .. }) => vec![shelf_view::remove_image(name)],
        Some(Ask::Volume { word, typed, .. }) => {
            vec![shelf_view::remove_volume(word, typed, wakes)]
        }
        Some(Ask::Clean) => vec![disk_view::yes_question()],
        Some(Ask::CleanVolumes { typed }) => vec![disk_view::typed_question(typed, wakes)],
        None => {
            let mut keys = keys.to_vec();
            if crate::draw_home::fits(pen.area) {
                let search = Key {
                    key: "^k",
                    does: top::search::DOES.to_owned(),
                };
                let at = keys.iter().position(|k| k.key == "?").unwrap_or(keys.len());
                keys.insert(at, search);
            }
            pen.put_keys(last, &keys_line(&keys, usize::from(pen.area.width)));
            return;
        }
    };
    // A question is read whole and what is typed into it stays in sight: it wraps, upwards from the last row.
    let width = usize::from(pen.area.width);
    // A name longer than a row goes on under itself: it says what is about to be done to whom.
    let rows: Vec<Line> = asked.iter().flat_map(|l| whole(l, width)).collect();
    let above = u16::try_from(rows.len()).unwrap_or(u16::MAX);
    let first = pen.area.height.saturating_sub(above);
    for (y, row) in (first..).zip(&rows) {
        pen.put(y, &Line::of(" ".repeat(width)));
        pen.put(y, row);
    }
}

/// The sheet of keys, over whatever screen it was opened from.
pub(crate) fn sheet(m: &Model, pen: &mut Pen<'_>) {
    let width = usize::from(pen.area.width);
    let mut lines = top::actions::keys_sheet(&m.inv, width);
    // A short window loses the blank rows first, then says that it could not hold them all.
    let room = usize::from(pen.area.height.saturating_sub(1));
    if lines.len() > room {
        lines.retain(|l| l.width() > 0);
    }
    if lines.len() > room {
        let gone = lines.len() + 1 - room;
        lines.truncate(room.saturating_sub(1));
        lines.push(Line::new().dim(format!(" … {gone} more lines: a taller window shows them")));
    }
    for (n, line) in lines.iter().enumerate() {
        pen.put(u16::try_from(n).unwrap_or(u16::MAX), line);
    }
    let keys = keys_line(&top::actions::sheet_legend(), usize::from(pen.area.width));
    pen.put_keys(pen.area.height.saturating_sub(1), &keys);
}

/// The first row: the crumbs, and at the right what is there.
pub(crate) fn head(m: &Model, steps: &[&str], right: &Line, pen: &mut Pen<'_>) {
    let left = crumbs(&m.inv, steps);
    pen.put(0, &left);
    pen.pill(0, &left, m.inv.program());
    pen.put_right_line(0, left.width(), right);
}

/// Where a screen's body is drawn in a window: inside the frame where there is room for one, else the whole width
/// from the third row to the row above the keys.
pub(crate) fn body_area(window: Rect) -> Rect {
    if crate::draw_home::fits(window) {
        // The row above the keys stays free: a question stands there.
        Rect::new(2, ABOVE + 1, window.width - 4, window.height - ABOVE - 4)
    } else {
        Rect::new(
            0,
            ABOVE,
            window.width,
            window.height.saturating_sub(ABOVE + 1),
        )
    }
}

/// The pen for a screen's body, framed like the home screen's panels where the window has the room. A body draws
/// from its own row 0.
pub(crate) fn body<'b>(pen: &'b mut Pen<'_>, title: &str) -> Pen<'b> {
    let window = Rect::new(0, 0, pen.area.width, pen.area.height);
    let inside = body_area(window);
    if crate::draw_home::fits(window) {
        let r = Rect::new(
            inside.x - 1,
            inside.y - 1,
            inside.width + 2,
            inside.height + 2,
        );
        let edge = pen.paint.ink(Ink::Accent);
        let none = Line::new();
        draw_panel::frame(pen, r, &Line::new().bright(title), &none, &none, edge);
    }
    let area = Rect::new(
        pen.area.x + inside.x,
        pen.area.y + inside.y,
        inside.width,
        inside.height,
    )
    .intersection(pen.area);
    Pen {
        buf: &mut *pen.buf,
        area,
        paint: pen.paint,
    }
}

/// A table of the shelf under its titles, the selected row kept in sight.
fn table(m: &Model, t: &Table, pen: &mut Pen<'_>) {
    let t = &t.fitted(usize::from(pen.area.width));
    let widths = t.widths();
    let cells = |cells: Vec<Line>| {
        let mut l = Line::of("   ");
        for (cell, width) in cells.into_iter().zip(&widths) {
            let fill = width.saturating_sub(cell.width());
            l = l.then(cell).text(" ".repeat(fill));
        }
        l
    };
    let titles = t.titles.iter().map(|t| Line::of(t.clone())).collect();
    pen.put(
        0,
        &Line::new().dim(cells(titles).plain().trim_end().to_owned()),
    );
    let mut room = usize::from(pen.area.height.saturating_sub(2));
    // A list longer than its room gives a row up to say how much is out of sight.
    if t.rows.len() > room {
        room = room.saturating_sub(1);
    }
    let first = (m.shelf.row + 1).saturating_sub(room);
    let more: Vec<String> = [
        (first, "↑"),
        (t.rows.len().saturating_sub(first + room), "↓"),
    ]
    .iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, way)| format!("{way} {n} more"))
    .collect();
    if !more.is_empty() {
        let y = 1 + u16::try_from(room).unwrap_or(0);
        pen.put(y, &Line::new().dim(format!("   {}", more.join("   "))));
    }
    for (n, row) in t.rows.iter().enumerate().skip(first).take(room) {
        let y = 1 + u16::try_from(n - first).unwrap_or(u16::MAX - 1);
        let line = cells(row.clone())
            .trim_end()
            .cut(usize::from(pen.area.width));
        if n == m.shelf.row {
            pen.put_selected(y, &line);
        } else {
            pen.put(y, &line);
        }
    }
}

/// The keys under a shelf's table; `⏎` while a container uses the selected row.
fn shelf_keys(m: &Model, any: bool) -> Vec<Key> {
    let mut keys = shelf_view::legend(any);
    if crate::screens::user_of(m).is_some() {
        let does = "its container".to_owned();
        keys.insert(0, Key { key: "⏎", does });
    }
    keys
}

fn images(m: &Model, pen: &mut Pen<'_>) {
    let lines = m.image_lines();
    let clean_up = m
        .reclaimable
        .as_ref()
        .map(doze_containers_view::fold::images_only);
    let summary = shelf::images_summary(&m.images, m.disk.as_ref(), clean_up.as_ref());
    let right = Line::of(shelf_view::counted(&summary, "image", "images"));
    head(m, &[View::Images.name()], &right, pen);
    notice(m, Some((lines.len(), m.images.len())), pen);
    let t = shelf_view::images(&lines);
    table(m, &t, &mut body(pen, "Images"));
    foot(m, &shelf_keys(m, !lines.is_empty()), pen);
}

fn volumes(m: &Model, pen: &mut Pen<'_>) {
    let lines = m.volume_lines();
    let summary = shelf::volumes_summary(&m.volumes);
    let right = Line::of(shelf_view::counted(&summary, "volume", "volumes"));
    head(m, &[View::Volumes.name()], &right, pen);
    notice(m, Some((lines.len(), m.volumes.len())), pen);
    let t = shelf_view::volumes(&lines, m.reclaimable.as_ref(), m.now_ms);
    table(m, &t, &mut body(pen, "Volumes"));
    foot(m, &shelf_keys(m, !lines.is_empty()), pen);
}

fn disk_screen(m: &Model, pen: &mut Pen<'_>) {
    let right = m.disk.as_ref().map(disk::summary).unwrap_or_default();
    head(m, &[View::Disk.name()], &Line::of(right), pen);
    notice(m, None, pen);
    disk_body(m, &mut body(pen, "Disk"));
    foot(
        m,
        &disk_view::legend(m.would().as_ref(), m.shelf.with_volumes),
        pen,
    );
}

fn disk_body(m: &Model, pen: &mut Pen<'_>) {
    let mut y = 0;
    // Writes the next line and says which row it took.
    let mut put = |l: &Line, pen: &mut Pen<'_>| {
        pen.put(y, l);
        y += 1;
        y - 1
    };
    if let Some(d) = &m.disk {
        for bar in disk_view::bars(d, m.reclaimable.as_ref()) {
            let line = bar.line(usize::from(pen.area.width));
            let said = line.plain();
            let block = |c: char| ('▏'..='▟').contains(&c);
            let from = said.chars().position(block);
            let wide = said.chars().filter(|c| block(*c)).count();
            let y = put(&line, pen);
            if let Some(from) = from {
                let at = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
                let ink = pen.paint.ink(Ink::Accent);
                pen.tint(Rect::new(at(from), y, at(wide), 1), ink);
            }
        }
    }
    put(&Line::new(), pen);
    if let Some(would) = m.would() {
        for l in disk_view::preview(&would, m.shelf.with_volumes, usize::from(pen.area.width)) {
            put(&l, pen);
        }
    }
    if let Some((went, before)) = &m.shelf.cleaned {
        put(&Line::new(), pen);
        put(&disk_view::cleaned(went, *before, m.disk.as_ref()), pen);
    }
}

fn engine_screen(m: &Model, pen: &mut Pen<'_>) {
    head(m, &[View::Engine.name()], &Line::new(), pen);
    notice(m, None, pen);
    engine_body(m, &mut body(pen, "Engine"));
    let mut keys = shelf_view::plain_legend();
    if m.engine.is_some() {
        let warm = Key {
            key: "[ ]",
            does: "warm time".to_owned(),
        };
        keys.insert(0, warm);
    }
    foot(m, &keys, pen);
}

fn engine_body(m: &Model, pen: &mut Pen<'_>) {
    if let Some(e) = &m.engine {
        let status = engine::Status {
            view: e,
            now_ms: m.now_ms,
            disk: m.disk.as_ref(),
            docker: None,
            last: wake::latest(e.last_wake.as_ref(), &m.containers),
            containers: &m.containers,
            os: m.os,
            inv: &m.inv,
        };
        let mut rows = engine::status(&status);
        rows.push(("", Line::new()));
        let warm = machine::warm_rows(e.warm_secs).into_iter().enumerate();
        rows.extend(warm.map(|(n, line)| (if n == 0 { "warm" } else { "" }, line)));
        for (n, (key, line)) in rows.into_iter().enumerate() {
            let y = u16::try_from(n).unwrap_or(u16::MAX);
            pen.put(y, &Line::of(format!(" {key:<9}")).then(line));
        }
    }
}

/// The most columns a long value is folded at, and what leads its further lines.
const HANGING: &str = "    ";

/// `text` as lines of at most `width` columns, nothing lost: a break in it is shown, and it goes on under itself.
pub(crate) fn folded(text: &str, width: usize) -> Vec<String> {
    let shown = text.replace('\n', "↵").replace('\t', "  ");
    let width = width.max(12);
    let mut out = Vec::new();
    let mut line = String::new();
    let mut used = 0;
    for c in shown.chars().filter(|c| !c.is_control()) {
        // Columns, not characters: a wide one takes two.
        let wide = Span::raw(&*c.encode_utf8(&mut [0; 4])).width();
        if used + wide > width {
            out.push(std::mem::take(&mut line));
            line.push_str(HANGING);
            used = HANGING.len();
        }
        line.push(c);
        used += wide;
    }
    out.push(line);
    out
}

/// `c` as Inspect shows it: its secrets masked until `v` asks for them.
fn shown_env(m: &Model, c: &Container) -> Vec<String> {
    if c.request.env.is_empty() {
        return details::env(c);
    }
    doze_containers_view::details::details(c, None)
        .env
        .into_iter()
        .map(|e| {
            let value = if m.reveal { e.value } else { e.masked };
            format!("{}={value}", e.name)
        })
        .collect()
}

/// Whether `c` was made with anything that is hidden until asked.
pub(crate) fn has_secrets(c: &Container) -> bool {
    doze_containers_view::details::details(c, None)
        .env
        .iter()
        .any(doze_containers_view::details::Env::secret)
}

/// `line` over as many rows as it takes: between words, and inside one only when it is longer than a row.
pub(crate) fn whole(line: &Line, room: usize) -> Vec<Line> {
    line.wrap(room)
        .into_iter()
        .flat_map(|l| {
            if l.width() <= room {
                vec![l]
            } else {
                let tone = l.0.first().map_or(Tone::Text, |s| s.tone);
                let rows = folded(&l.plain(), room).into_iter();
                rows.map(|row| Line::new().span(tone, row)).collect()
            }
        })
        .collect()
}

/// The facts pane: how it stands, why it stopped, and what is said of it.
fn facts_lines(m: &Model, c: &Container, width: usize) -> Vec<Line> {
    let d = details_of(m, c);
    let room = width.saturating_sub(2);
    let indented = |l: Line| Line::of(" ").then(l);
    let mut out: Vec<Line> = Line::of(d.sentence)
        .wrap(room)
        .into_iter()
        .map(indented)
        .collect();
    out.push(Line::new());
    // Why it stopped, when it failed: under the sentence, the facts after it.
    let why = why_lines(m, c);
    if !why.is_empty() {
        out.extend(why.into_iter().flat_map(|l| whole(&l, room)).map(indented));
        out.push(Line::new());
    }
    // The pane scrolls, so every graph has its rows. They lead the facts; of a container that does not run there
    // is one line to say so, which follows them.
    let mut graphs = crate::draw_vitals::lines(m.history.get(&c.id), c.phase, room, None);
    let facts = fact_lines(d.rows, room);
    if doze_containers_view::container::is_awake(c) {
        out.extend(graphs.into_iter().chain(facts).map(indented));
    } else {
        graphs.pop();
        out.extend(facts.into_iter().map(indented));
        out.push(Line::new());
        out.extend(graphs.into_iter().map(indented));
    }
    out
}

/// Every line of `pane` in `width` columns.
fn pane_lines(m: &Model, c: &Container, pane: Pane, width: usize) -> Vec<Line> {
    let text: Vec<String> = match pane {
        Pane::Facts => return facts_lines(m, c, width),
        // The files pane draws itself ([`crate::draw_files`]) and scrolls by its own state.
        Pane::Files => Vec::new(),
        Pane::Env => shown_env(m, c),
        Pane::Inspect => {
            let mut c = c.clone();
            if !c.request.env.is_empty() {
                c.request.env = shown_env(m, &c);
            }
            let json = serde_json::to_string_pretty(&c.view).unwrap_or_default();
            json.lines().map(str::to_owned).collect()
        }
    };
    let room = width.saturating_sub(2);
    text.iter()
        .flat_map(|l| folded(l, room))
        .map(|l| Line::of(format!(" {l}")))
        .collect()
}

/// The rows a pane's lines have in a body of `rows`: one fewer when they do not fit, for the note of what is left.
fn pane_rows(lines: usize, rows: u16) -> usize {
    let room = usize::from(rows.saturating_sub(1));
    if lines > room {
        room.saturating_sub(1)
    } else {
        room
    }
}

/// How far down the pane on screen can stand; without a window's size, as far as it is asked.
pub(crate) fn most_down(m: &Model) -> usize {
    let (Some((w, h)), Screen::Details { pane, .. }, Some(c)) = (m.size, &m.screen, m.detailed())
    else {
        return usize::MAX;
    };
    let area = body_area(Rect::new(0, 0, w, h));
    let lines = pane_lines(m, c, *pane, usize::from(area.width)).len();
    lines.saturating_sub(pane_rows(lines, area.height))
}

/// What is said of `c`: the details screen's words, which the home screen's panel says too.
pub(crate) fn details_of(m: &Model, c: &Container) -> details::Details {
    let about = About {
        containers: &m.containers,
        engine: m.engine.as_ref(),
        volumes: &m.volumes,
        images: &m.images,
        now_ms: m.now_ms,
        os: m.os,
        here: m.here,
        inv: m.inv,
        // The terminal UI reads no doze stack: it never says one is off.
        stack_off: false,
    };
    details::details(c, &about)
}

/// The facts as lines of `room` columns: each under its key, the keys' column as wide as the longest key and a
/// space (`from containers` is fifteen), a value too long for the window going on under itself.
pub(crate) fn fact_lines(rows: Vec<(String, Line)>, room: usize) -> Vec<Line> {
    let w = rows
        .iter()
        .map(|(k, _)| k.chars().count())
        .max()
        .unwrap_or(0)
        .max(14)
        + 1;
    let room = room.saturating_sub(w + 1).max(20);
    let mut lines = Vec::new();
    for (key, value) in rows {
        for (n, line) in value.wrap(room).into_iter().enumerate() {
            let key = if n == 0 { key.as_str() } else { "" };
            lines.push(Line::new().dim(format!("{key:<w$}")).then(line.cut(room)));
        }
    }
    lines
}

fn details_screen(m: &Model, pane: Pane, down: usize, pen: &mut Pen<'_>) {
    let Some(c) = m.detailed() else {
        gone(m, pen);
        return;
    };
    let d = details_of(m, c);
    // A long name gives way, so how it stands is always said.
    let taken = m.inv.program().chars().count() + d.state.width() + 8;
    let name = middle(
        &c.name,
        usize::from(pen.area.width).saturating_sub(taken).max(12),
    );
    head(m, &[&name], &d.state, pen);
    pen.put(1, &Line::new().dim(format!(" {}", d.about)));
    notice(m, None, pen);
    let title = match pane {
        Pane::Facts => "Facts",
        Pane::Env => "Environment",
        Pane::Inspect => "Inspect",
        Pane::Files => top::files::TITLE,
    };
    if pane == Pane::Files {
        crate::draw_files::draw(m, c, &mut body(pen, title));
        foot(m, &crate::draw_files::keys(m), pen);
        return;
    }
    pane_body(m, c, pane, down, &mut body(pen, title));
    let mut keys = details::legend(c, m.vm(), pane, m.here);
    if pane != Pane::Facts && has_secrets(c) {
        let does = if m.reveal {
            "hide secrets"
        } else {
            "show secrets"
        };
        let at = keys.len().saturating_sub(1);
        keys.insert(
            at,
            Key {
                key: "v",
                does: does.to_owned(),
            },
        );
    }
    if m.shown().len() > 1 {
        let at = keys.len().saturating_sub(1);
        let does = "other containers".to_owned();
        keys.insert(at, Key { key: "[ ]", does });
    }
    foot(m, &keys, pen);
}

/// The details of a container that is no longer there: removed, or made again under another id.
fn gone(m: &Model, pen: &mut Pen<'_>) {
    head(m, &["(removed)"], &Line::new(), pen);
    notice(m, None, pen);
    pen.put(2, &Line::of(" That container is gone."));
    let keys = [Key {
        key: "esc",
        does: "back".to_owned(),
    }];
    foot(m, &keys, pen);
}

/// One pane of the details screen, from line `down`, saying how much is above and below.
fn pane_body(m: &Model, c: &Container, pane: Pane, down: usize, pen: &mut Pen<'_>) {
    let lines = pane_lines(m, c, pane, usize::from(pen.area.width));
    let rows = pane_rows(lines.len(), pen.area.height);
    let down = down.min(lines.len().saturating_sub(rows));
    // The text panes stand off the top by a row.
    let top = u16::from(pane != Pane::Facts);
    for (n, line) in lines.iter().skip(down).take(rows).enumerate() {
        pen.put(top + u16::try_from(n).unwrap_or(u16::MAX - 1), line);
    }
    let below = lines.len().saturating_sub(down + rows);
    if down + below > 0 {
        let more: Vec<String> = [(down, "above"), (below, "below")]
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, way)| format!("{n} {way}"))
            .collect();
        let note = format!(" … {} · j k scroll", more.join(", "));
        pen.put(
            top + u16::try_from(rows).unwrap_or(0),
            &Line::new().dim(note),
        );
    }
}

/// Draws the screen the person is on, when it is not the table of containers.
pub(crate) fn draw(m: &Model, pen: &mut Pen<'_>) {
    match &m.screen {
        Screen::Containers => {}
        Screen::Details { pane, down, .. } => details_screen(m, *pane, *down, pen),
        Screen::Images => images(m, pen),
        Screen::Volumes => volumes(m, pen),
        Screen::Disk => disk_screen(m, pen),
        Screen::Engine => engine_screen(m, pen),
        Screen::Settings => crate::draw_prefs::screen(m, pen),
        Screen::Stack(kind) => crate::draw_stack::draw(m, kind, pen),
    }
}

/// Why the container on the details screen stopped, as lines, when it failed: from the lines read of its log.
pub(crate) fn why_lines(m: &Model, c: &Container) -> Vec<Line> {
    let read = m.why.as_ref().filter(|(id, _)| *id == c.id);
    let read = read.map(|(_, lines)| lines.as_deref());
    let lines = read.and_then(Result::ok).unwrap_or_default();
    let facts = doze_containers_view::why::Facts {
        lines,
        notices: &m.notices,
        images: &m.images,
        arch: &m.arch,
        os: m.os,
        inv: m.inv,
    };
    doze_containers_view::why::why(c, &facts)
        .map(|w| match read {
            Some(Ok(_)) => w,
            Some(Err(why)) => doze_containers_view::why::unread(w, why),
            None => doze_containers_view::why::before_the_log(w),
        })
        .map(|w| doze_containers_view::why::lines(&w))
        .unwrap_or_default()
}
