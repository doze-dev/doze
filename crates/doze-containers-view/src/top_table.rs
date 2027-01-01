//! The live table as a whole: its order, its groups, and the shape it takes in a window.

use super::MARGIN;
use super::row::{Column, TopRow};
use crate::Container;
use crate::Here;
use crate::container::{self, GroupKind, Memory};
use crate::invocation::Invocation;
use doze_containers_proto::control::ContainerStatsView;
use doze_display::natural_cmp;
use doze_order::Order;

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

    /// Said when a number key orders by a column that the window does not show: `sorted by wakes`.
    #[must_use]
    pub fn said(self) -> String {
        let by = match self.by {
            Column::Name => "name",
            Column::State => "state",
            Column::Cpu => "cpu",
            Column::Mem => "memory",
            Column::Address => "address",
            Column::Wakes => "how often each woke",
            Column::WokeBy => "which woke last",
            Column::For => "how long in its state",
        };
        let turned = if self.reversed {
            ", the other way round"
        } else {
            ""
        };
        format!("sorted by {by}{turned}")
    }

    /// Orders `rows`: names and states as words, figures largest first.
    pub fn apply(self, rows: &mut [TopRow]) {
        use std::cmp::Ordering;
        let memory = |r: &TopRow| match r.memory {
            Memory::Now(b) => b,
            Memory::Slept(_) | Memory::Unknown => 0,
        };
        rows.order_by(|a, b| {
            let o = match self.by {
                Column::Name => Ordering::Equal,
                Column::State => a.row.state.cmp(&b.row.state),
                Column::Cpu => b
                    .cpu
                    .unwrap_or(-1.0)
                    .partial_cmp(&a.cpu.unwrap_or(-1.0))
                    .unwrap_or(Ordering::Equal),
                Column::Mem => memory(b).cmp(&memory(a)),
                Column::Address => a.row.address.cmp(&b.row.address),
                Column::Wakes => b.wakes.cmp(&a.wakes),
                Column::WokeBy => b.woke_at_ms.cmp(&a.woke_at_ms),
                Column::For => b.since_ms.cmp(&a.since_ms),
            };
            let o = o.then_with(|| natural_cmp(&a.row.name, &b.row.name));
            if self.reversed { o.reverse() } else { o }
        });
    }
}

/// A group of the table: a Compose project or a stack by name, then the containers on their own.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// What the group is: a Compose project, a doze stack, or the containers on their own.
    pub kind: GroupKind,
    /// `shop · compose`, `shop · stack`, `on their own`.
    pub heading: String,
    /// Its rows, in the sort's order.
    pub rows: Vec<TopRow>,
}

fn heading(kind: &GroupKind) -> String {
    kind.tag().unwrap_or_else(|| kind.label().to_owned())
}

/// What the table is made from.
#[derive(Debug, Clone, Copy)]
pub struct Table<'a> {
    /// Every container the engine holds.
    pub containers: &'a [Container],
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
    /// How far a name gets on this machine.
    pub here: Here,
}

/// The table's groups: projects and stacks by name, the containers on their own last; a group the filter empties
/// is left out.
#[must_use]
pub fn groups(t: &Table<'_>) -> Vec<Group> {
    let mut by_kind = container::groups(t.containers);
    by_kind.order_by(|a, b| {
        let own = |k: &GroupKind| *k == GroupKind::OnTheirOwn;
        own(&a.0)
            .cmp(&own(&b.0))
            .then_with(|| natural_cmp(a.0.label(), b.0.label()))
    });
    by_kind
        .into_iter()
        .filter_map(|(kind, members)| {
            let mut rows: Vec<TopRow> = members
                .into_iter()
                .map(|c| {
                    let live = t.stats.iter().find(|s| s.id == c.id);
                    let mut row = TopRow::of(c, live, t.containers, t.inv, t.now_ms, t.here);
                    if t.stopping.contains(&c.id) && super::actions::can_end(c) {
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
                kind,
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
    /// Each address's zone gives way (`db…:5432`).
    pub narrow: bool,
}

/// The name column's width before anything else gives way to a long name, and the least it is cut to before the
/// address goes, and at all (each with the gap after it).
const NAME_LONG: usize = 34;
const NAME_SHORT: usize = 20;
const NAME_LEAST: usize = 10;

fn widths(groups: &[Group], columns: &[Column], narrow: bool, name: usize) -> Vec<(Column, usize)> {
    columns
        .iter()
        .map(|&col| {
            let widest = groups
                .iter()
                .flat_map(|g| &g.rows)
                .map(|r| r.cell(col, narrow).width() + 2)
                .max()
                .unwrap_or(0);
            let floor = match (col, narrow) {
                (Column::Address, true) => 9,
                _ => col.floor(),
            };
            let width = widest.max(floor);
            match col {
                Column::Name => (col, width.min(name)),
                _ => (col, width),
            }
        })
        .collect()
}

/// The table's shape in a window `width` columns wide: every column when they fit. Otherwise a long name is cut,
/// then columns go in a fixed order (wakes, cpu, for, last woke by), then each address's zone gives way
/// (`db…:5432`), the memory, more of the name, and last the address. The name and the state always stay, an
/// address is never cut, and nothing wraps.
#[must_use]
pub fn shape(groups: &[Group], width: usize) -> Shape {
    let total = |cols: &[(Column, usize)]| MARGIN + cols.iter().map(|c| c.1).sum::<usize>();
    let fits = |cols: &[(Column, usize)]| total(cols) <= width;
    let mut shown: Vec<Column> = Column::ALL.to_vec();
    let (mut narrow, mut name) = (false, usize::MAX);
    // What the name may have once every other column has what it needs.
    let left = |shown: &[Column], narrow, least: usize| {
        let others: usize = widths(groups, shown, narrow, 0).iter().map(|c| c.1).sum();
        width.saturating_sub(MARGIN + others).max(least)
    };
    let mut columns = widths(groups, &shown, narrow, name);
    if !fits(&columns) {
        name = NAME_LONG;
        columns = widths(groups, &shown, narrow, name);
    }
    // What woke them says nothing when nothing has: it goes first then. Readings (cpu, memory) come a moment
    // after the view opens, so their columns keep their place without one.
    let empty = |col: &Column| {
        let said = groups.iter().flat_map(|g| &g.rows);
        let mut said = said.map(|r| r.cell(*col, false).plain());
        matches!(col, Column::Wakes | Column::WokeBy) && said.all(|s| s == "-")
    };
    if !fits(&columns) {
        shown.retain(|c| !empty(c));
        columns = widths(groups, &shown, narrow, name);
    }
    for gone in Column::DROPPED {
        if fits(&columns) {
            return Shape { columns, narrow };
        }
        shown.retain(|c| *c != gone);
        columns = widths(groups, &shown, narrow, name);
    }
    if !fits(&columns) {
        narrow = true;
        columns = widths(groups, &shown, narrow, name);
    }
    if !fits(&columns) {
        shown.retain(|c| *c != Column::Mem);
        columns = widths(groups, &shown, narrow, name);
    }
    if !fits(&columns) {
        name = left(&shown, narrow, NAME_SHORT).min(name);
        columns = widths(groups, &shown, narrow, name);
    }
    if !fits(&columns) {
        shown.retain(|c| *c != Column::Address);
        name = left(&shown, narrow, NAME_LEAST);
        columns = widths(groups, &shown, narrow, name);
    }
    Shape { columns, narrow }
}
