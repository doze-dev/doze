//! The list as a colour terminal shows it: the counts and what sleeping gives back on top, a heading for each stack
//! or project, and a bar of what each container holds. A pipe gets the plain table (`container.rs`).

use crate::paint::Paint;
use crate::table::{self, Give};
use doze_containers_client::control::{ContainerPhase, ContainerView};
use doze_containers_view::container::{self, GroupKind, HEADER, Memory, Row};
use doze_containers_view::text::Mark;
use doze_containers_view::{Line, Look};

/// A memory bar's cells.
const BAR: usize = 8;

const GIVES: [Give; 9] = [
    Give::Cut("NAME", 32),
    Give::Cut("IMAGE", 24),
    Give::Drop("IN STATE"),
    Give::Cut("NAME", 24),
    Give::Cut("IMAGE", 16),
    Give::Drop(" "),
    Give::Drop("MEM"),
    Give::Drop("IMAGE"),
    Give::Cut("NAME", 16),
];

/// The counts by state, and the memory the sleepers gave back.
fn headline(items: &[ContainerView], p: Paint) -> String {
    let phase = |wanted: fn(&ContainerView) -> bool| items.iter().filter(|c| wanted(c)).count();
    let states = [
        (
            Look::Awake.glyph(),
            Look::Awake.tone(),
            phase(container::is_awake),
            "awake",
        ),
        (
            Look::Asleep.glyph(),
            Look::Asleep.tone(),
            phase(|c| c.phase == ContainerPhase::Asleep),
            "asleep",
        ),
        (
            Mark::CROSS.glyph,
            Mark::CROSS.tone,
            phase(|c| container::mark(c) == Mark::CROSS),
            "failed",
        ),
    ];
    let mut line = Line::new();
    for (glyph, tone, n, word) in states {
        if n > 0 {
            line = line.text("   ").span(tone, format!("{glyph} {n} {word}"));
        }
    }
    if let Some(saving) = doze_containers_view::top::saving(items, &[]) {
        line = line.dim(format!("   {} given back", saving.figure));
    }
    format!("  {}{}\n", p.pill("doze containers"), p.line(&line))
}

/// What `c` holds now against the most any one holds: a full track for the largest, an empty one for a sleeper.
fn bar(c: &ContainerView, most: u64) -> Line {
    let held = match Memory::of(c) {
        Memory::Unknown => return Line::new(),
        Memory::Slept(_) => 0,
        Memory::Now(b) => b,
    };
    let cells = u64::try_from(BAR).unwrap_or(1);
    let filled = held.saturating_mul(cells).div_ceil(most.max(1));
    let filled = usize::try_from(filled).unwrap_or(BAR).min(BAR);
    Line::new()
        .good("━".repeat(filled))
        .dim("━".repeat(BAR - filled))
}

/// The headline, then the table with a heading where the stack or project changes.
pub(crate) fn draw(items: &[ContainerView], now_ms: u64, fronted: bool, p: Paint) -> String {
    let most = items
        .iter()
        .filter_map(|c| match Memory::of(c) {
            Memory::Now(b) => Some(b),
            Memory::Slept(_) | Memory::Unknown => None,
        })
        .max()
        .unwrap_or(0);
    let [mark, name, state, image, address, mem, age, _] = HEADER;
    let header = [mark, name, state, image, address, " ", mem, age];
    let rows: Vec<Vec<Line>> = items
        .iter()
        .map(|c| {
            let mut cells = Row::of(c, now_ms, fronted).cells();
            // The project is said by the heading above it.
            cells.truncate(HEADER.len() - 1);
            cells.insert(5.min(cells.len()), bar(c, most));
            cells
        })
        .collect();
    // With nothing but containers run by hand, a heading would say nothing.
    let grouped = items
        .iter()
        .any(|c| GroupKind::of(c) != GroupKind::OnTheirOwn);
    let mut heads: Vec<(usize, String)> = Vec::new();
    let mut last = None;
    for (i, c) in items.iter().enumerate() {
        let kind = GroupKind::of(c);
        if grouped && last.as_ref() != Some(&kind) {
            heads.push((i, kind.label().to_owned()));
            last = Some(kind);
        }
    }
    format!(
        "{}{}\n",
        headline(items, p),
        table::grouped(&header, &rows, p, &GIVES, &heads)
    )
}

#[cfg(test)]
#[path = "terminal_list_tests.rs"]
mod tests;
