//! The home screen of a window wide enough for it: what sleeping gives back, the containers as a list of two lines
//! each, and beside the list what the details screen says of the selected one. A narrower window keeps the table
//! ([`crate::draw`]).

use crate::draw::Pen;
use crate::draw_panel::frame;
use crate::draw_vitals::{self, spells, sweep};
use crate::model::Model;
use crate::paint::Ink;
use doze_containers_client::control::ContainerPhase;
use doze_containers_view::Container;
use doze_containers_view::text::{Mark, middle};
use doze_containers_view::top::{self, Group, Saving, TopRow};
use doze_containers_view::{Line, Tone};
use ratatui_core::layout::Rect;
use ratatui_core::style::Modifier;

/// The narrowest and the shortest window the two panels stand side by side in.
const WIDE: u16 = 110;
const TALL: u16 = 18;
/// The shortest window that also has room for what sleeping gives back.
const WITH_SAVING: u16 = 24;

/// Whether `area` has room for this screen.
pub(crate) fn fits(area: Rect) -> bool {
    area.width >= WIDE && area.height >= TALL
}

/// Draws it under the header and the line of counts.
pub(crate) fn draw(m: &Model, groups: &[Group], pen: &mut Pen<'_>) {
    let (width, height) = (pen.area.width, pen.area.height);
    let mut top = 3;
    if height >= WITH_SAVING
        && let Some(saving) = top::saving(&m.containers, &m.stats)
    {
        // A blank row sets it off from the counts, where the window can spare one.
        let y = if height > WITH_SAVING + 4 { 3 } else { 2 };
        saving_panel(&saving, Rect::new(1, y, width - 2, 4), pen);
        top = y + 4;
    }
    // A blank row and the keys stand under the panels; a question takes the blank one.
    let tall = height.saturating_sub(top + 2);
    let list_width = (width / 100 * 46 + width % 100 * 46 / 100).clamp(54, 76);
    list_panel(m, groups, Rect::new(1, top, list_width, tall), pen);
    let beside = Rect::new(
        list_width + 2,
        top,
        width.saturating_sub(list_width + 3),
        tall,
    );
    if let Some(kind) = &m.on_group {
        crate::draw_stack::beside(m, kind, beside, pen);
    } else if let Some(c) = m.selected() {
        about_panel(m, c, beside, pen);
        toast(m, beside, pen);
    }
}

fn saving_panel(s: &Saving, r: Rect, pen: &mut Pen<'_>) {
    let edge = pen.paint.ink(Ink::Line);
    frame(pen, r, &Line::new(), &Line::new(), &Line::new(), edge);
    let inner = usize::from(r.width.saturating_sub(4));
    let said = Line::new()
        .bright(s.figure.clone())
        .text(format!(" {}", s.words));
    pen.at(r.x + 2, r.y + 1, r.width - 4, &said);
    let beside = format!("● {} held", doze_containers_view::format::bytes(s.awake));
    let beside_width = beside.chars().count();
    if s.awake > 0 && said.width() + beside_width + 4 <= inner {
        let x = r.x + r.width - 2 - u16::try_from(beside_width).unwrap_or(0);
        pen.at(x, r.y + 1, r.width, &Line::new().good(beside));
    }
    // The awake ones' share of all that is held or given back.
    let all = u128::from(s.awake) + u128::from(s.asleep);
    let share = (u128::from(s.awake) * inner as u128) / all.max(1);
    let held = usize::try_from(share).unwrap_or(inner).min(inner);
    let rest = if pen.paint.color { "▆" } else { "░" };
    let (awake, ghost) = (pen.paint.ink(Ink::Awake), pen.paint.ink(Ink::Ghost));
    pen.text(r.x + 2, r.y + 2, &"▆".repeat(held), awake);
    let from = r.x + 2 + u16::try_from(held).unwrap_or(0);
    pen.text(from, r.y + 2, &rest.repeat(inner - held), ghost);
}

/// One entry of the list: a group's name, or a container.
enum Entry<'a> {
    Heading(&'a Group),
    Row(&'a TopRow),
}

impl Entry<'_> {
    fn lines(&self, gap: usize) -> usize {
        match self {
            Entry::Heading(_) => 1,
            Entry::Row(_) => 2 + gap,
        }
    }
}

/// A card's second line: its image and its address. The image gives way first, so that an address stays whole.
fn about_line(image: &str, address: &str, width: usize) -> String {
    if address == "-" {
        return middle(image, width);
    }
    let left = width.saturating_sub(address.chars().count() + 3);
    if left >= 8 {
        format!("{} · {address}", middle(image, left))
    } else {
        middle(address, width)
    }
}

/// The heading of the group the card at `first` is in, when that heading has scrolled off.
fn heading_over<'a>(entries: &[Entry<'a>], first: usize) -> Option<&'a Group> {
    if !matches!(entries.get(first), Some(Entry::Row(_))) {
        return None;
    }
    entries.get(..first)?.iter().rev().find_map(|e| match e {
        Entry::Heading(h) => Some(*h),
        Entry::Row(_) => None,
    })
}

/// A group's heading inside the list, on the selection's band when it is the one selected.
fn group(m: &Model, g: &Group, r: Rect, y: u16, pen: &mut Pen<'_>) {
    let mut style = pen.paint.ink(Ink::Muted);
    if pen.paint.color {
        style = style.add_modifier(Modifier::BOLD);
    }
    pen.text(
        r.x + 2,
        y,
        &middle(&g.heading, usize::from(r.width - 4)),
        style,
    );
    if m.on_group.as_ref() == Some(&g.kind) {
        pen.band(Rect::new(r.x + 1, y, r.width - 2, 1));
    }
}

fn list_panel(m: &Model, groups: &[Group], r: Rect, pen: &mut Pen<'_>) {
    let entries: Vec<Entry<'_>> = groups
        .iter()
        .flat_map(|g| std::iter::once(Entry::Heading(g)).chain(g.rows.iter().map(Entry::Row)))
        .collect();
    let room = usize::from(r.height.saturating_sub(2));
    let all = |gap| entries.iter().map(|e| e.lines(gap)).sum::<usize>();
    // A blank line between containers, while there is room for all of them so.
    let gap = usize::from(all(1) <= room + 1);
    let selected = |e: &Entry<'_>| match e {
        Entry::Heading(g) => m.on_group.as_ref() == Some(&g.kind),
        Entry::Row(row) => m.on_group.is_none() && Some(&row.id) == m.selected.as_ref(),
    };
    let at = entries.iter().position(selected).unwrap_or(0);
    let through: usize = entries.iter().take(at + 1).map(|e| e.lines(gap)).sum();
    let (mut first, mut gone) = (0, 0);
    let pin = |first| usize::from(heading_over(&entries, first).is_some());
    while through.saturating_sub(gone + gap) + pin(first) > room && first < at {
        gone += entries.get(first).map_or(1, |e| e.lines(gap));
        first += 1;
    }
    let (mut y, mut drawn) = (0, first);
    if let Some(heading) = heading_over(&entries, first) {
        group(m, heading, r, r.y + 1, pen);
        y = 1;
    }
    for entry in entries.iter().skip(first) {
        if y + entry.lines(0) > room {
            break;
        }
        let row_y = r.y + 1 + u16::try_from(y).unwrap_or(0);
        match entry {
            Entry::Heading(g) => group(m, g, r, row_y, pen),
            Entry::Row(row) => card(m, row, r, row_y, pen),
        }
        y += entry.lines(gap);
        drawn += 1;
    }
    let rows = |e: &[Entry<'_>]| e.iter().filter(|e| matches!(e, Entry::Row(_))).count();
    let above = rows(entries.get(..first).unwrap_or_default());
    let below = rows(entries.get(drawn..).unwrap_or_default());
    let more: Vec<String> = [(above, "↑"), (below, "↓")]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, way)| format!("{way} {n} more"))
        .collect();
    let shown = rows(&entries);
    let edge = pen.paint.ink(Ink::Accent);
    frame(
        pen,
        r,
        &Line::new().bright("Containers"),
        &Line::new().dim(shown.to_string()),
        &Line::new().dim(more.join("   ")),
        edge,
    );
}

/// A container's two lines: mark, name, state and memory; under them image, address and how long.
fn card(m: &Model, row: &TopRow, r: Rect, y: u16, pen: &mut Pen<'_>) {
    let inner = usize::from(r.width.saturating_sub(4));
    let (state_width_u16, figure_width) = (12_u16, 9);
    let state_width = usize::from(state_width_u16);
    let name_width = inner.saturating_sub(2 + state_width + figure_width + 1);
    let mark = if row.row.mark != Mark::CROSS && row.dim() {
        Tone::Dim
    } else {
        row.row.mark.tone
    };
    let name_tone = if row.stopped && row.row.mark != Mark::CROSS {
        Tone::Dim
    } else {
        Tone::Bright
    };
    let name = middle(&row.row.name, name_width);
    let pad = name_width.saturating_sub(name.chars().count()) + 1;
    let figure = row.memory.text();
    let first = Line::new()
        .span(mark, row.row.mark.glyph)
        .text(" ")
        .span(name_tone, name)
        .text(" ".repeat(pad))
        .span(row.row.tone, format!("{:<state_width$}", row.row.state))
        .span(row.memory.tone(), format!("{figure:>figure_width$}"));
    pen.at(r.x + 2, y, r.width - 4, &first);
    let phase = m
        .containers
        .iter()
        .find(|c| c.id == row.id)
        .map(|c| c.phase);
    // Asleep and waking have colours of their own here, which the table's two quiet tones do not say.
    let ink = match phase {
        // Frozen or stopped, it is at rest: not a thing to look into.
        Some(ContainerPhase::Asleep | ContainerPhase::Dozing) => Some(Ink::Asleep),
        Some(ContainerPhase::Waking) => Some(Ink::Waking),
        _ => None,
    };
    if let Some(ink) = ink {
        let style = pen.paint.ink(ink);
        let state_x = r.x + 4 + u16::try_from(name_width + 1).unwrap_or(0);
        pen.tint(Rect::new(r.x + 2, y, 1, 1), style);
        pen.tint(Rect::new(state_x, y, state_width_u16, 1), style);
    }
    if phase == Some(ContainerPhase::Waking) {
        pen.text(r.x + 2, y, top::ring(m.now_ms), pen.paint.ink(Ink::Waking));
    }
    let age = row.row.age.clone();
    let about_width = inner.saturating_sub(2 + age.chars().count() + 1);
    let about = about_line(&row.row.image, &row.row.address, about_width);
    let pad = about_width.saturating_sub(about.chars().count()) + 1;
    let second = Line::of("  ").dim(format!("{about}{}{age}", " ".repeat(pad)));
    pen.at(r.x + 2, y + 1, r.width - 4, &second);
    if m.on_group.is_none() && m.selected.as_ref() == Some(&row.id) {
        pen.band(Rect::new(r.x + 1, y, r.width - 2, 2));
    }
}

/// What the details screen says of `c`, in a panel.
fn about_panel(m: &Model, c: &Container, r: Rect, pen: &mut Pen<'_>) {
    if r.width < 30 {
        return;
    }
    let d = crate::draw_screens::details_of(m, c);
    let edge = pen.paint.ink(Ink::Line);
    // A long name is cut so that how it stands is still said.
    let room = usize::from(r.width).saturating_sub(d.state.width() + 11);
    let title = middle(&c.name, room.max(12));
    frame(
        pen,
        r,
        &Line::new().bright(title.clone()),
        &d.state,
        &Line::new(),
        edge,
    );
    let inside = Rect::new(r.x + 2, r.y + 1, r.width - 4, r.height.saturating_sub(2));
    let room = usize::from(inside.width);
    let mut head: Vec<Line> = Line::new().dim(d.about.clone()).wrap(room);
    head.push(Line::new());
    head.extend(Line::of(d.sentence.clone()).wrap(room));
    head.push(Line::new());
    let mut y = written(head, inside, 0, pen);
    if c.phase == ContainerPhase::Waking {
        y += sweep(m.now_ms, inside, y, pen);
    }
    // How to reach it stands out, as a line to type.
    let mut rows = few_of_each(d.rows);
    if let Some(at) = rows.iter().position(|(k, _)| k == "connect") {
        let (_, line) = rows.remove(at);
        let typed = Line::new().dim("$ ").cool(line.plain());
        let mut lines = vec![Line::new().bright("Connect")];
        lines.extend(typed.wrap(room));
        lines.push(Line::new());
        y += written(lines, inside, y, pen);
    }
    // The graphs take half of what is left at most, and never less than one graph's rows where those are left: the
    // facts under them are the panel's too.
    let left = usize::from(inside.height.saturating_sub(y));
    let most = (left / 2).max(4).min(left);
    let history = m.history.get(&c.id);
    let graphs = draw_vitals::lines(history, c.phase, room, Some(most));
    y += written(graphs, inside, y, pen);
    if let Some(h) = history {
        y += spells(h, m.now_ms, inside, y, pen);
    }
    let mut under = crate::draw_screens::why_lines(m, c);
    if !under.is_empty() {
        under.push(Line::new());
    }
    let stopped = !under.is_empty();
    under.extend(crate::draw_screens::fact_lines(rows, room));
    // A failed one has said its lines above, with why it stopped.
    if !stopped {
        under.extend(last_lines(m, c));
    }
    let lines = under.len();
    let wrote = written(under, inside, y, pen);
    if usize::from(wrote) < lines {
        let note = Line::new().dim("d shows the rest");
        frame(pen, r, &Line::new().bright(title), &d.state, &note, edge);
    }
}

/// The facts with no more than two under one key: a container with twelve ports says two and how many more.
fn few_of_each(rows: Vec<(String, Line)>) -> Vec<(String, Line)> {
    const SHOWN: usize = 2;
    let mut out: Vec<(String, Line)> = Vec::new();
    let mut counts: Vec<(String, usize)> = Vec::new();
    for (key, value) in rows {
        let at = counts
            .iter()
            .position(|(k, _)| *k == key)
            .unwrap_or_else(|| {
                counts.push((key.clone(), 0));
                counts.len() - 1
            });
        let Some((_, n)) = counts.get_mut(at) else {
            continue;
        };
        *n += 1;
        if *n <= SHOWN {
            out.push((key, value));
        }
    }
    for (key, n) in counts.into_iter().filter(|(_, n)| *n > SHOWN) {
        if let Some(at) = out.iter().rposition(|(k, _)| *k == key) {
            let more = Line::new().dim(format!("and {} more", n - SHOWN));
            out.insert(at + 1, (String::new(), more));
        }
    }
    out
}

/// The end of `c`'s kept log, once it is read.
fn last_lines(m: &Model, c: &Container) -> Vec<Line> {
    const SHOWN: usize = 4;
    let lines = match m.why.as_ref().filter(|(id, _)| *id == c.id) {
        Some((_, Ok(lines))) if !lines.is_empty() => lines,
        Some((_, Err(why))) => {
            let unread = doze_containers_view::why::unread_line(why);
            return vec![Line::new(), Line::new().dim(unread)];
        }
        _ => return Vec::new(),
    };
    let mut out = vec![
        Line::new(),
        Line::new()
            .bright("Last lines")
            .dim("  reading wakes nothing"),
    ];
    let from = lines.len().saturating_sub(SHOWN);
    out.extend(lines.iter().skip(from).map(|l| Line::new().dim(l.clone())));
    out
}

/// Writes `lines` from row `y` of `r`, as far as it goes; the rows they took.
fn written(lines: Vec<Line>, r: Rect, y: u16, pen: &mut Pen<'_>) -> u16 {
    let room = usize::from(r.width);
    let mut n = 0;
    for line in lines
        .into_iter()
        .take(usize::from(r.height.saturating_sub(y)))
    {
        pen.at(r.x, r.y + y + n, r.width, &line.cut(room));
        n += 1;
    }
    n
}

/// What last woke and how long it took, for as long as the header says it, in the panel's lower corner.
fn toast(m: &Model, beside: Rect, pen: &mut Pen<'_>) {
    let Some(woke) = &m.woke else { return };
    let Some(c) = m
        .containers
        .iter()
        .find(|c| Some(&c.id) == woke.container.as_ref())
    else {
        return;
    };
    let took = doze_containers_view::format::took(woke.wake.took_ms);
    // A long name gives way, so the time it took is always said.
    let after = format!(" woke in {took}");
    let name_room = usize::from(beside.width).saturating_sub(10 + after.chars().count());
    let head = format!("{}{after}", middle(&c.name, name_room.max(8)));
    let why = doze_containers_view::wake::short(&woke.wake, c, &m.containers, &m.inv);
    let longest = head.chars().count().max(why.chars().count()) + 2;
    let width = u16::try_from(longest + 4)
        .unwrap_or(u16::MAX)
        .min(beside.width.saturating_sub(4));
    if width < 24 || beside.height < 10 {
        return;
    }
    let r = Rect::new(
        beside.x + beside.width - width - 2,
        beside.y + beside.height - 5,
        width,
        4,
    );
    for y in r.y..r.y + r.height {
        let blank = " ".repeat(usize::from(r.width));
        pen.text(r.x, y, &blank, ratatui_core::style::Style::reset());
    }
    let edge = pen.paint.ink(Ink::Awake);
    frame(pen, r, &Line::new(), &Line::new(), &Line::new(), edge);
    let room = usize::from(r.width - 4);
    let first = Line::new().good("✓ ").bright(head);
    pen.at(r.x + 2, r.y + 1, r.width - 4, &first.cut(room));
    let second = Line::of("  ").dim(why);
    pen.at(r.x + 2, r.y + 2, r.width - 4, &second.cut(room));
}
