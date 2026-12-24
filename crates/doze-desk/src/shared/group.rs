//! The group "Shared" at the head of the Containers list: a row for each, with who uses it.

use std::time::SystemTime;

use doze_containers_view::list::Status;
use doze_display::{self as words, Look as Word};

use super::Shared;
use crate::containers::ListGroup;
use crate::containers::order::{Sort, SortBy};
use crate::overview::{Look, Row};

/// The group's key and its title.
pub const GROUP: &str = "shared";
const TITLE: &str = "Shared";
const SUB: &str = "one copy of each, used by every stack that asks for it";

/// What of the list's filters it counts under.
fn status(l: Word) -> Status {
    match l {
        Word::Awake | Word::Dozing | Word::Waking => Status::Awake,
        Word::Off | Word::Paused => Status::Stopped,
        Word::Failed | Word::Crashing | Word::SetupFailed => Status::Failed,
        _ => Status::Asleep,
    }
}

fn row(s: &Shared, now: SystemTime) -> Row {
    let v = s.words();
    let look = words::look(&v);
    let using: Vec<&str> = s.using().map(|u| u.stack.as_str()).collect();
    let ram = u64::try_from(s.view.ram).unwrap_or(0);
    Row {
        name: s.name.clone(),
        kind: "container".to_owned(),
        look: Look::of(look),
        engine: s.image.clone(),
        mem: if words::awake_now(&v) && ram > 0 {
            doze_containers_view::format::bytes(ram)
        } else {
            String::new()
        },
        because: if using.is_empty() {
            "no stack uses it".to_owned()
        } else {
            using.join(", ")
        },
        because_tone: "dim",
        awake: words::awake_now(&v),
        trouble: words::troubled(&v),
        address: s.view.address.clone(),
        on: !s.view.disabled,
        up: v
            .started_at
            .filter(|_| words::awake_now(&v))
            .map(|t| words::ago(now.duration_since(t).unwrap_or_default()))
            .unwrap_or_default(),
        shared: s.image.clone(),
        ..Row::default()
    }
}

/// The group, narrowed to `chosen` and ordered as the list is; `None` when nothing is shared, or none is left.
#[must_use]
pub fn group(
    all: &[Shared],
    (chosen, sort): (Option<Status>, Sort),
    now: SystemTime,
) -> Option<ListGroup> {
    let mut shown: Vec<&Shared> = all
        .iter()
        .filter(|s| chosen.is_none_or(|c| status(words::look(&s.words())) == c))
        .collect();
    match sort.by {
        SortBy::Name => {}
        SortBy::Memory => shown.sort_by_key(|s| std::cmp::Reverse(s.view.ram)),
        SortBy::Created => {
            shown.sort_by_key(|s| std::cmp::Reverse(s.view.started_at.to_system_time()));
        }
    }
    if sort.reversed {
        shown.reverse();
    }
    let rows: Vec<Row> = shown.into_iter().map(|s| row(s, now)).collect();
    (!rows.is_empty()).then(|| ListGroup {
        key: GROUP.to_owned(),
        title: TITLE.to_owned(),
        sub: SUB.to_owned(),
        rows,
        project: None,
    })
}
