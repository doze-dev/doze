//! The live table's columns and one row of it: the list's row with what only a live view has.

use crate::Container;
use crate::Here;
use crate::container::{GroupKind, Memory, Row};
use crate::format::took;
use crate::invocation::Invocation;
use crate::text::{Line, Mark};
use crate::wake;
use doze_containers_proto::control::{ContainerPhase, ContainerStatsView};
use doze_display::Tone;

/// A column of the table, in the order they stand; the number keys `1` to `8` sort by them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    State,
    Cpu,
    Mem,
    Address,
    Wakes,
    WokeBy,
    For,
}

impl Column {
    /// Every column, in order.
    pub const ALL: [Column; 8] = [
        Column::Name,
        Column::State,
        Column::Cpu,
        Column::Mem,
        Column::Address,
        Column::Wakes,
        Column::WokeBy,
        Column::For,
    ];
    /// The columns a narrow window gives up, first to last; after them each address's zone gives way (`db…:5432`).
    pub const DROPPED: [Column; 4] = [Column::Wakes, Column::Cpu, Column::For, Column::WokeBy];

    /// Its title.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Column::Name => "NAME",
            Column::State => "STATE",
            Column::Cpu => "CPU",
            Column::Mem => "MEM",
            Column::Address => "ADDRESS",
            Column::Wakes => "WAKES",
            Column::WokeBy => "LAST WOKE BY",
            Column::For => "IN STATE",
        }
    }

    /// The least it is given, with the gap after it.
    pub(super) const fn floor(self) -> usize {
        match self {
            Column::Name => 15,
            // `exited (1)` and its gap: a filter that hides the stopped rows does not move the table.
            Column::State => 12,
            Column::Cpu | Column::Wakes => 7,
            Column::Mem => 10,
            Column::Address => 13,
            Column::WokeBy => 21,
            Column::For => 10,
        }
    }

    /// The column a number key names (`1` is the first).
    #[must_use]
    pub fn of_key(digit: char) -> Option<Column> {
        let n = usize::try_from(digit.to_digit(10)?).ok()?;
        Column::ALL.get(n.checked_sub(1)?).copied()
    }
}

/// One row of the live table.
#[derive(Debug, Clone, PartialEq)]
pub struct TopRow {
    /// The container's id: what a key acts on.
    pub id: String,
    /// The list's row: mark, name, state word, address, age.
    pub row: Row,
    /// CPU now, in percent of one CPU, from the last sample.
    pub cpu: Option<f64>,
    /// What it holds now (the last sample, else what the engine keeps) or held when it fell asleep.
    pub memory: Memory,
    /// Times it was woken from sleep.
    pub wakes: u32,
    /// What last woke it and how long that took, as every wake figure is said: `a connection 702 ms`.
    pub woke_by: Option<String>,
    /// When it was last woken, and since when it is in its state: what the sort keys read.
    pub woke_at_ms: u64,
    /// Since when it has been in its state, in milliseconds since the epoch.
    pub since_ms: u64,
    /// The words a filter looks in: name, image, group, address (every port at it), state.
    pub hay: String,
    /// It does not run and will not by itself (exited, or never started): its whole row is dim.
    pub stopped: bool,
}

impl TopRow {
    /// The row of `c` with its last sample, as of `now_ms`.
    #[must_use]
    pub fn of(
        c: &Container,
        live: Option<&ContainerStatsView>,
        all: &[Container],
        inv: &Invocation,
        now_ms: u64,
        here: Here,
    ) -> TopRow {
        let row = Row::of(c, now_ms, here);
        let more = crate::address::of(c, here)
            .map(|a| a.more.join(" "))
            .unwrap_or_default();
        let running = matches!(c.phase, ContainerPhase::Running | ContainerPhase::Dozing);
        let live = live.filter(|_| running);
        let memory = live.map_or_else(|| Memory::of(c), |s| Memory::Now(s.memory_bytes));
        let since = match c.phase {
            ContainerPhase::Asleep => c.slept_at_ms.or(c.started_ms),
            ContainerPhase::Created => Some(c.created_ms),
            _ => c.started_ms,
        };
        let group = GroupKind::of(c);
        let hay = format!(
            "{} {} {} {} {more} {}",
            c.name,
            c.image,
            group.label(),
            row.address,
            row.state
        )
        .to_lowercase();
        TopRow {
            id: c.id.clone(),
            cpu: live.and_then(|s| s.cpu_percent),
            memory,
            wakes: c.wakes,
            woke_by: c
                .last_wake
                .as_ref()
                .map(|w| format!("{} {}", wake::short(w, c, all, inv), took(w.took_ms))),
            woke_at_ms: c.last_wake.as_ref().map_or(0, |w| w.at_ms),
            since_ms: since.unwrap_or(0),
            stopped: matches!(c.phase, ContainerPhase::Exited | ContainerPhase::Created),
            row,
            hay,
        }
    }

    /// Whether every word of `filter` is in its name, image, group, address or state.
    #[must_use]
    pub fn matches(&self, filter: &str) -> bool {
        filter
            .split_whitespace()
            .all(|w| self.hay.contains(&w.to_lowercase()))
    }

    /// What stands under `column`; `narrow` cuts the address's zone (`db…:5432`).
    #[must_use]
    pub fn cell(&self, column: Column, narrow: bool) -> Line {
        let dash = || "-".to_owned();
        // A failure keeps its name and its red word: it is what the person is looking for.
        let said = self.row.mark == Mark::CROSS && matches!(column, Column::Name | Column::State);
        let quiet = !said
            && self.dim()
            && (self.stopped || matches!(column, Column::Name | Column::Cpu | Column::Mem));
        let l = match column {
            Column::Name => Line::of(self.row.name.clone()),
            Column::State => Line::new().span(self.row.tone, self.row.state.clone()),
            Column::Cpu => Line::of(self.cpu.map_or_else(dash, |p| format!("{p:.1}%"))),
            Column::Mem => Line::new().span(self.memory.tone(), self.memory.text()),
            Column::Address if narrow => Line::of(crate::address::narrow(&self.row.address)),
            Column::Address => Line::of(self.row.address.clone()),
            Column::Wakes if self.wakes == 0 => Line::of("-"),
            Column::Wakes => Line::of(self.wakes.to_string()),
            Column::WokeBy => Line::of(self.woke_by.clone().unwrap_or_else(dash)),
            Column::For => Line::of(self.row.age.clone()),
        };
        if quiet { Line::new().dim(l.plain()) } else { l }
    }

    /// Whether it holds nothing now (asleep or stopped): its mark, name and figures are dim.
    #[must_use]
    pub fn dim(&self) -> bool {
        self.row.mark.tone == Tone::Dim || self.row.mark == Mark::CROSS
    }
}
