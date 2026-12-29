//! The Containers list as the person arranged it: narrowed to one status from the list head's
//! filters (All, Awake, Asleep, Stopped, Failed, each with its count, each only when it has something), and its rows
//! ordered inside their groups by name, memory or age (a column's header, pressed again, reverses it). The status
//! words and what counts under each are doze-containers-view's (`list::Status`). The filter alone says what shows:
//! All is every container, the stopped ones too, so each filter's count is the rows it shows;
//! there is no second switch for the stopped ones.

use doze_containers_view::Container;
use doze_containers_view::container::Memory;
pub use doze_containers_view::list::Status;

use super::census::Census;
use super::state::EngineState;
use super::tab::ListPage;
use crate::overview::Row;

/// What the rows are ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortBy {
    /// By name, A first: the list's own order.
    #[default]
    Name,
    /// The most memory held now first.
    Memory,
    /// The newest first.
    Created,
}

impl SortBy {
    /// Its header.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            SortBy::Name => "Name",
            SortBy::Memory => "Memory",
            SortBy::Created => "Created",
        }
    }
}

/// The rows' order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sort {
    pub by: SortBy,
    /// The other way round.
    pub reversed: bool,
}

impl Sort {
    /// The order after `by`'s header is pressed: by it, or the other way round when it is the one already.
    #[must_use]
    pub fn pressed(self, by: SortBy) -> Sort {
        Sort {
            by,
            reversed: self.by == by && !self.reversed,
        }
    }

    /// The arrow beside the header sorted by: `↑` while the smallest comes first (names from A, the least memory,
    /// the oldest), `↓` while the largest does; nothing beside the others.
    #[must_use]
    pub fn arrow(self, by: SortBy) -> &'static str {
        if self.by != by {
            return "";
        }
        if (by == SortBy::Name) == self.reversed {
            "↓"
        } else {
            "↑"
        }
    }
}

/// One of the list head's filters: its status (`None`: All), its words with the count, and whether it is the one on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chip {
    pub status: Option<Status>,
    pub label: String,
    pub on: bool,
}

/// The status the list is narrowed to: `chosen`, while anything still counts under it; else none (All).
#[must_use]
pub fn effective(e: &EngineState, chosen: Option<Status>) -> Option<Status> {
    chosen.filter(|s| Census::of(e).statuses().iter().any(|(x, _)| x == s))
}

/// The list head's filters, All first; none while fewer than two statuses have anything (there is nothing to
/// narrow).
#[must_use]
pub fn chips(e: &EngineState, chosen: Option<Status>) -> Vec<Chip> {
    let census = Census::of(e);
    let counts = census.statuses();
    if counts.len() < 2 {
        return Vec::new();
    }
    let on = effective(e, chosen);
    std::iter::once(Chip {
        status: None,
        label: format!("All {}", census.all),
        on: on.is_none(),
    })
    .chain(counts.iter().map(|(s, n)| Chip {
        status: Some(*s),
        label: match e.is_last_word() {
            true => super::last_word::chip(s.word(), *n),
            false => format!("{} {n}", s.word()),
        },
        on: on == Some(*s),
    }))
    .collect()
}

fn held(c: &Container) -> u64 {
    match Memory::of(c) {
        Memory::Now(b) => b,
        Memory::Slept(_) | Memory::Unknown => 0,
    }
}

/// `p` (the page with every container, `tab::containers` with `all`) narrowed to `chosen` and ordered by `sort`,
/// each row's Created cell said as of `now_ms` (`2d`); a group left empty goes.
#[must_use]
pub fn arrange(
    mut p: ListPage,
    e: &EngineState,
    (chosen, sort): (Option<Status>, Sort),
    now_ms: u64,
) -> ListPage {
    let on = effective(e, chosen);
    let of = |r: &Row| e.containers.iter().find(|c| c.name == r.name);
    for g in &mut p.groups {
        g.rows
            .retain(|r| on.is_none_or(|s| of(r).is_some_and(|c| Status::of(c) == s)));
        for r in &mut g.rows {
            if let Some(c) = of(r) {
                r.up = doze_containers_view::format::span(now_ms.saturating_sub(c.created_ms));
            }
        }
        g.rows.sort_by(|a, b| {
            let (ca, cb) = (of(a), of(b));
            let o = match sort.by {
                SortBy::Name => std::cmp::Ordering::Equal,
                SortBy::Memory => cb.map_or(0, held).cmp(&ca.map_or(0, held)),
                SortBy::Created => cb
                    .map_or(0, |c| c.created_ms)
                    .cmp(&ca.map_or(0, |c| c.created_ms)),
            };
            let o = o.then_with(|| a.name.cmp(&b.name));
            if sort.reversed { o.reverse() } else { o }
        });
    }
    p.groups.retain(|g| !g.rows.is_empty());
    p
}

#[cfg(test)]
#[path = "order_tests.rs"]
mod tests;
