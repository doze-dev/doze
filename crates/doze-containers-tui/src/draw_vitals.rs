//! What the panel shows of a container's life: its memory as the samples have told it, how long it has been awake,
//! asleep and off since the view opened, and the sweep while it wakes.

use crate::draw::Pen;
use crate::history::{History, Spell};
use crate::paint::Ink;
use doze_containers_view::Line;
use doze_containers_view::format::{bytes, span};
use ratatui_core::layout::Rect;

const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// `Memory 43 MB` over its latest samples, from row `y` of `r`; the rows it took.
pub(crate) fn memory(h: &History, r: Rect, y: u16, pen: &mut Pen<'_>) -> u16 {
    let width = usize::from(r.width);
    let shown: Vec<u64> = h
        .memory
        .iter()
        .skip(h.memory.len().saturating_sub(width))
        .copied()
        .collect();
    let (Some(&now), Some(&most)) = (shown.last(), shown.iter().max()) else {
        return 0;
    };
    if shown.len() < 2 || most == 0 || y + 2 > r.height {
        return 0;
    }
    let said =
        Line::new()
            .bright("Memory")
            .dim(format!("  {}, at most {}", bytes(now), bytes(most)));
    pen.at(r.x, r.y + y, r.width, &said);
    let spark: String = shown
        .iter()
        .map(|&v| {
            let step = (u128::from(v) * 7) / u128::from(most);
            BARS.get(usize::try_from(step).unwrap_or(7))
                .copied()
                .unwrap_or('█')
        })
        .collect();
    let ink = pen.paint.ink(Ink::Awake);
    pen.text(r.x, r.y + y + 1, &spark, ink);
    3
}

fn ink_of(spell: Spell) -> Ink {
    match spell {
        Spell::Awake => Ink::Awake,
        Spell::Asleep => Ink::Asleep,
        Spell::Off => Ink::Line,
    }
}

fn word(spell: Spell) -> &'static str {
    match spell {
        Spell::Awake => "awake",
        Spell::Asleep => "asleep",
        Spell::Off => "off",
    }
}

/// The spells since the view opened as one bar, each as long as it lasted, once there has been a change; the rows
/// it took.
pub(crate) fn spells(h: &History, now_ms: u64, r: Rect, y: u16, pen: &mut Pen<'_>) -> u16 {
    let lasted = h.lasted(now_ms);
    let all: u64 = lasted.iter().map(|(_, ms)| *ms).sum();
    if lasted.len() < 2 || all == 0 || y + 3 > r.height {
        return 0;
    }
    pen.at(
        r.x,
        r.y + y,
        r.width,
        &Line::new().bright("Since you opened this"),
    );
    let width = u64::from(r.width);
    let mut passed = 0;
    for (spell, ms) in &lasted {
        let from = passed * width / all;
        passed += ms;
        let cells = passed * width / all - from;
        let bar = "▆".repeat(usize::try_from(cells).unwrap_or(0));
        let ink = pen.paint.ink(ink_of(*spell));
        pen.text(
            r.x + u16::try_from(from).unwrap_or(0),
            r.y + y + 1,
            &bar,
            ink,
        );
    }
    let mut totals: Vec<(Spell, u64)> = Vec::new();
    for (spell, ms) in lasted {
        match totals.iter_mut().find(|(s, _)| *s == spell) {
            Some(total) => total.1 += ms,
            None => totals.push((spell, ms)),
        }
    }
    let said: Vec<String> = totals
        .iter()
        .map(|(s, ms)| format!("{} {}", word(*s), span(*ms)))
        .collect();
    pen.at(
        r.x,
        r.y + y + 2,
        r.width,
        &Line::new().dim(said.join(" · ")),
    );
    4
}

/// A light running along a rule while a container wakes; the rows it took.
pub(crate) fn sweep(now_ms: u64, r: Rect, y: u16, pen: &mut Pen<'_>) -> u16 {
    if y + 1 > r.height || r.width < 8 {
        return 0;
    }
    let width = usize::from(r.width);
    let lit = width / 4;
    let at = usize::try_from(now_ms / 60).unwrap_or(0) % (width + lit);
    let (quiet, ink) = (pen.paint.ink(Ink::Line), pen.paint.ink(Ink::Waking));
    pen.text(r.x, r.y + y, &"━".repeat(width), quiet);
    let from = at.saturating_sub(lit);
    let cells = at.min(width).saturating_sub(from);
    pen.text(
        r.x + u16::try_from(from).unwrap_or(0),
        r.y + y,
        &"━".repeat(cells),
        ink,
    );
    2
}
