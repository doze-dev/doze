//! The live table as a whole: its order, its groups, and the shape it takes in a window.

use super::MARGIN;
use super::row::{Column, TopRow};
use crate::container::{self, GroupKind, Memory};
use crate::invocation::Invocation;
use doze_containers_proto::control::{ContainerStatsView, ContainerView};

/// How the rows are ordered inside their groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    /// The column sorted by.
    pub by: Column,
    /// Last first.
    pub reversed: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Sort {
            by: Column::Name,
            reversed: false,
        }
    }
}

impl Sort {
    /// The order after the number key for `column` is pressed: that column, or the other way round when it is
    /// the one sorted by already.
    #[must_use]
    pub fn pressed(self, column: Column) -> Sort {
        Sort {
            by: column,
            reversed: self.by == column && !self.reversed,
        }
    }

    /// Orders `rows`: names and states as words, figures largest first.
    pub fn apply(self, rows: &mut [TopRow]) {
        use std::cmp::Ordering;
        let memory = |r: &TopRow| match r.memory {
            Memory::Now(b) => b,
            Memory::Slept(_) | Memory::Unknown => 0,
        };
        rows.sort_by(|a, b| {
            let o = match self.by {
                Column::Name => Ordering::Equal,
                Column::State => a.row.state.cmp(&b.row.state),
                Column::Cpu => b
                    .cpu
                    .unwrap_or(-1.0)
                    .partial_cmp(&a.cpu.unwrap_or(-1.0))
                    .unwrap_or(Ordering::Equal),
                Column::Mem => memory(b).cmp(&memory(a)),
                Column::Ports => a
                    .host_port
                    .unwrap_or(u16::MAX)
                    .cmp(&b.host_port.unwrap_or(u16::MAX)),
                Column::Wakes => b.wakes.cmp(&a.wakes),
                Column::WokeBy => b.woke_at_ms.cmp(&a.woke_at_ms),
                Column::For => b.since_ms.cmp(&a.since_ms),
            };
            let o = o.then_with(|| a.row.name.cmp(&b.row.name));
            if self.reversed { o.reverse() } else { o }
        });
    }
}

/// A group of the table: a Compose project or a stack by name, then the containers on their own.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// `shop · compose`, `shop · stack`, `on their own`.
    pub heading: String,
    /// Its rows, in the sort's order.
    pub rows: Vec<TopRow>,
}

fn heading(kind: &GroupKind) -> String {
    match kind {
        GroupKind::OnTheirOwn => kind.label().to_owned(),
        GroupKind::Compose(n) => format!("{n} · compose"),
        GroupKind::Stack(n) => format!("{n} · stack"),
    }
}

/// What the table is made from.
#[derive(Debug, Clone, Copy)]
pub struct Table<'a> {
    /// Every container the engine holds.
    pub containers: &'a [ContainerView],
    /// The last sample of each running one.
    pub stats: &'a [ContainerStatsView],
    /// The ids of the containers asked to stop and not yet said to have: their state says so, in place.
    pub stopping: &'a [String],
    /// The filter's words; empty shows all.
    pub filter: &'a str,
    /// The order inside a group.
    pub sort: Sort,
    /// How the program was typed.
    pub inv: &'a Invocation,
    /// Now, in milliseconds since the epoch.
    pub now_ms: u64,
}

/// The table's groups: projects and stacks by name, the containers on their own last; a group the filter empties
/// is left out.
#[must_use]
pub fn groups(t: &Table<'_>) -> Vec<Group> {
    let mut by_kind = container::groups(t.containers);
    by_kind.sort_by(|a, b| {
        let own = |k: &GroupKind| *k == GroupKind::OnTheirOwn;
        own(&a.0)
            .cmp(&own(&b.0))
            .then_with(|| a.0.label().cmp(b.0.label()))
    });
    by_kind
        .into_iter()
        .filter_map(|(kind, members)| {
            let mut rows: Vec<TopRow> = members
                .into_iter()
                .map(|c| {
                    let live = t.stats.iter().find(|s| s.id == c.id);
                    let mut row = TopRow::of(c, live, t.containers, t.inv, t.now_ms);
                    if t.stopping.contains(&c.id) && super::actions::can_stop(c) {
                        row.row.state = super::actions::STOPPING.to_owned();
                        row.row.tone = super::actions::STOPPING_TONE;
                    }
                    row
                })
                .filter(|r| r.matches(t.filter))
                .collect();
            t.sort.apply(&mut rows);
            (!rows.is_empty()).then(|| Group {
                heading: heading(&kind),
                rows,
            })
        })
        .collect()
}

/// The columns a window shows and how wide each is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    /// Each column shown with its width (the gap after it included).
    pub columns: Vec<(Column, usize)>,
    /// Ports are cut to the host's port alone.
    pub host_only: bool,
}

fn widths(groups: &[Group], columns: &[Column], host_only: bool) -> Vec<(Column, usize)> {
    columns
        .iter()
        .map(|&col| {
            let widest = groups
                .iter()
                .flat_map(|g| &g.rows)
                .map(|r| r.cell(col, host_only).width() + 2)
                .max()
                .unwrap_or(0);
            let floor = match (col, host_only) {
                (Column::Ports, true) => 7,
                _ => col.floor(),
            };
            (col, widest.max(floor))
        })
        .collect()
}

/// The table's shape in a window `width` columns wide: every column when they fit; otherwise columns go in a
/// fixed order (wakes, cpu, for, last woke by), then the ports are cut to the host's port. Nothing wraps.
#[must_use]
pub fn shape(groups: &[Group], width: usize) -> Shape {
    let fits = |cols: &[(Column, usize)]| MARGIN + cols.iter().map(|c| c.1).sum::<usize>() <= width;
    let mut shown: Vec<Column> = Column::ALL.to_vec();
    let mut columns = widths(groups, &shown, false);
    for gone in Column::DROPPED {
        if fits(&columns) {
            return Shape {
                columns,
                host_only: false,
            };
        }
        shown.retain(|c| *c != gone);
        columns = widths(groups, &shown, false);
    }
    if fits(&columns) {
        return Shape {
            columns,
            host_only: false,
        };
    }
    Shape {
        columns: widths(groups, &shown, true),
        host_only: true,
    }
}
