//! The live table's columns and one row of it: the list's row with what only a live view has.

use crate::container::{self, GroupKind, Memory, Row};
use crate::format::seconds;
use crate::invocation::Invocation;
use crate::text::{Line, Mark};
use crate::wake;
use doze_containers_proto::control::{ContainerPhase, ContainerStatsView, ContainerView, WakeView};
use doze_display::Tone;

/// A column of the table, in the order they stand; the number keys `1` to `8` sort by them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    State,
    Cpu,
    Mem,
    Ports,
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
        Column::Ports,
        Column::Wakes,
        Column::WokeBy,
        Column::For,
    ];
    /// The columns a narrow window gives up, first to last; after them the ports are cut to the host's port.
    pub const DROPPED: [Column; 4] = [Column::Wakes, Column::Cpu, Column::For, Column::WokeBy];

    /// Its title.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Column::Name => "NAME",
            Column::State => "STATE",
            Column::Cpu => "CPU",
            Column::Mem => "MEM",
            Column::Ports => "PORTS",
            Column::Wakes => "WAKES",
            Column::WokeBy => "LAST WOKE BY",
            Column::For => "FOR",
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
            Column::Ports => 13,
            Column::WokeBy => 21,
            Column::For => 5,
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
    /// The host's side of its first published port.
    pub host_port: Option<u16>,
    /// Times it was woken from sleep.
    pub wakes: u32,
    /// What last woke it and how long that took: `a connection 0.7 s`.
    pub woke_by: Option<String>,
    /// When it was last woken, and since when it is in its state: what the sort keys read.
    pub woke_at_ms: u64,
    /// Since when it has been in its state, in milliseconds since the epoch.
    pub since_ms: u64,
    /// The words a filter looks in: name, image, group, ports, state.
    pub hay: String,
    /// It does not run and will not by itself (exited, or never started): its whole row is dim.
    pub stopped: bool,
}

/// What woke a container, cut short for a column: `a connection`, `docker start pg`.
fn short_cause(w: &WakeView, c: &ContainerView, all: &[ContainerView], inv: &Invocation) -> String {
    let said = wake::cause(&w.cause, Some(c), all, inv);
    match said.split_once(" to :") {
        Some((what, _)) => what.to_owned(),
        None => said,
    }
}

impl TopRow {
    /// The row of `c` with its last sample, as of `now_ms`.
    #[must_use]
    pub fn of(
        c: &ContainerView,
        live: Option<&ContainerStatsView>,
        all: &[ContainerView],
        inv: &Invocation,
        now_ms: u64,
    ) -> TopRow {
        let row = Row::of(c, now_ms);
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
            "{} {} {} {} {}",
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
            host_port: container::ports(c).iter().find_map(|p| p.host),
            wakes: c.wakes,
            woke_by: c
                .last_wake
                .as_ref()
                .map(|w| format!("{} {}", short_cause(w, c, all, inv), seconds(w.took_ms))),
            woke_at_ms: c.last_wake.as_ref().map_or(0, |w| w.at_ms),
            since_ms: since.unwrap_or(0),
            stopped: matches!(c.phase, ContainerPhase::Exited | ContainerPhase::Created),
            row,
            hay,
        }
    }

    /// Whether every word of `filter` is in its name, image, group, ports or state.
    #[must_use]
    pub fn matches(&self, filter: &str) -> bool {
        filter
            .split_whitespace()
            .all(|w| self.hay.contains(&w.to_lowercase()))
    }

    /// What stands under `column`; `host_only` cuts the ports to the host's port.
    #[must_use]
    pub fn cell(&self, column: Column, host_only: bool) -> Line {
        let dash = || "-".to_owned();
        let quiet = self.dim()
            && (self.stopped || matches!(column, Column::Name | Column::Cpu | Column::Mem));
        let l = match column {
            Column::Name => Line::of(self.row.name.clone()),
            Column::State => Line::new().span(self.row.tone, self.row.state.clone()),
            Column::Cpu => Line::of(self.cpu.map_or_else(dash, |p| format!("{p:.1}%"))),
            Column::Mem => Line::new().span(self.memory.tone(), self.memory.text()),
            Column::Ports if host_only => {
                Line::of(self.host_port.map_or_else(dash, |p| p.to_string()))
            }
            Column::Ports => Line::of(self.row.address.clone()),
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
