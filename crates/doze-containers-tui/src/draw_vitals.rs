//! What is shown of a container's life: its memory, CPU, network traffic and processes as the samples have told
//! them, how long it has been awake, asleep and off since the view opened, and the sweep while it wakes.
//!
//! The four graphs stand two abreast where there is room for two, else one under another. Where there are not rows
//! for all of them the last go first (processes, then the network, then CPU, then memory), and what has lost its
//! graph is still said, in words, on one line under the ones that kept theirs. Nothing is squeezed and nothing wraps.

use crate::draw::Pen;
use crate::history::{History, Spell};
use crate::paint::Ink;
use doze_containers_client::control::ContainerPhase;
use doze_containers_view::Line;
use doze_containers_view::format::span;
use doze_containers_view::top::vitals::{self, Flow, Vital};
use ratatui_core::layout::Rect;

const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// The narrowest two graphs stand side by side in, and the columns between them.
const ABREAST: usize = 52;
const BETWEEN: usize = 4;

/// One figure's graph: what it says, its samples, and the least its tallest bar stands for, so that a figure that
/// hardly moves (a tenth of a percent of CPU, a few bytes a second) is drawn low and not as a mountain range.
struct Graph {
    said: Vital,
    samples: Vec<u64>,
    least: u64,
}

impl Graph {
    /// The latest samples as bars, as many as `width` columns hold. Nothing for a figure with no sample.
    fn bars(&self, width: usize) -> String {
        let top = self.samples.iter().copied().max().unwrap_or(0);
        let top = u128::from(top.max(self.least).max(1));
        self.samples
            .iter()
            .skip(self.samples.len().saturating_sub(width))
            .map(|&v| {
                let step = usize::try_from(u128::from(v) * 7 / top).unwrap_or(7);
                BARS.get(step).copied().unwrap_or('█')
            })
            .collect()
    }
}

/// A percentage in hundredths, as a graph's whole number.
fn hundredths(percent: f64) -> u64 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    // WHY: kept samples are finite and not negative, and a cast of one too large stops at the most a u64 holds
    let whole = (percent * 100.0).round() as u64;
    whole
}

/// The four graphs of `h`, the one kept longest first.
fn graphs(h: &History) -> Vec<Graph> {
    let memory: Vec<u64> = h.memory.iter().copied().collect();
    let now = memory.last().copied().unwrap_or(0);
    let most = memory.iter().copied().max().unwrap_or(0);
    let cpu_most = h.cpu.iter().copied().fold(0.0, f64::max);
    let flow = match h.net.back() {
        Some(&(rx, tx)) => Flow::Rate { rx, tx },
        None if h.networked() => Flow::Soon,
        None => Flow::None,
    };
    let pids: Vec<u64> = h.pids.iter().map(|&p| u64::from(p)).collect();
    vec![
        Graph {
            said: vitals::memory(now, most),
            samples: memory,
            least: 1,
        },
        Graph {
            said: vitals::cpu(h.cpu.back().copied(), cpu_most),
            samples: h.cpu.iter().map(|&p| hundredths(p)).collect(),
            least: 1000,
        },
        Graph {
            said: vitals::network(flow),
            samples: h
                .net
                .iter()
                .map(|&(rx, tx)| rx.saturating_add(tx))
                .collect(),
            least: 1024,
        },
        Graph {
            said: vitals::processes(
                h.pids.back().copied().unwrap_or(0),
                h.pids.iter().copied().max().unwrap_or(0),
            ),
            samples: pids,
            least: 1,
        },
    ]
}

/// The rows `graphed` graphs take, `abreast` to a row, with the line for the rest and the blank row under all.
fn rows_of(graphed: usize, abreast: usize, all: usize) -> usize {
    let bands = graphed.div_ceil(abreast);
    bands * 2 + bands.saturating_sub(1) + usize::from(graphed < all) + 1
}

/// One row of graphs: each one's name and figure, and under them its bars.
fn band(graphs: &[Graph], cell: usize, out: &mut Vec<Line>) {
    let (mut titles, mut bars) = (Line::new(), Line::new());
    for (n, g) in graphs.iter().enumerate() {
        // A cell is filled to its width by the one after it, so the last leaves no blanks behind.
        let from = n * (cell + BETWEEN);
        let blanks = |l: &Line| " ".repeat(from.saturating_sub(l.width()));
        titles = titles
            .clone()
            .text(blanks(&titles))
            .then(g.said.title(cell));
        bars = bars.clone().text(blanks(&bars)).good(g.bars(cell));
    }
    out.push(titles);
    out.push(bars);
}

/// The vitals of a container in `phase` as lines of `width` columns, in at most `rows` rows (`None`: as many as
/// they take), a blank one last. A container that does not run says so in one line; one that runs and has not been
/// sampled says that it waits.
pub(crate) fn lines(
    h: Option<&History>,
    phase: ContainerPhase,
    width: usize,
    rows: Option<usize>,
) -> Vec<Line> {
    let room = rows.unwrap_or(usize::MAX);
    if room < 2 || width < 8 {
        return Vec::new();
    }
    if let Some(said) = vitals::unmeasured(phase) {
        return vec![said.cut(width), Line::new()];
    }
    let Some(h) = h.filter(|h| !h.memory.is_empty()) else {
        return vec![vitals::waiting().cut(width), Line::new()];
    };
    let all = graphs(h);
    let abreast = if width >= ABREAST { 2 } else { 1 };
    let cell = (width - BETWEEN * (abreast - 1)) / abreast;
    let graphed = (0..=all.len())
        .rev()
        .find(|n| rows_of(*n, abreast, all.len()) <= room)
        .unwrap_or(0);
    let mut out = Vec::new();
    let (drawn, rest) = all.split_at(graphed.min(all.len()));
    for (n, row) in drawn.chunks(abreast).enumerate() {
        if n > 0 {
            out.push(Line::new());
        }
        band(row, cell, &mut out);
    }
    if !rest.is_empty() {
        let said: Vec<Vital> = rest.iter().map(|g| g.said.clone()).collect();
        out.push(vitals::also(&said, width));
    }
    out.push(Line::new());
    out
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
