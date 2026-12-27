//! The group "Shared" at the head of the Containers list: a row for each, with who uses it.

use std::time::SystemTime;

use doze_containers_view::container::GroupKind;
use doze_containers_view::list::Status;
use doze_display::{self as words, Look as Word};

use super::Shared;
use crate::containers::order::{Sort, SortBy};
use crate::containers::{Counted, EngineState, ListGroup, ListPage};
use crate::overview::{Look, Row, and_list};

/// The group's key and its title.
pub const GROUP: &str = "shared";
const TITLE: &str = "Shared";
const SUB: &str = "one copy of each, for every stack that asks for it by name";

/// What of the list's filters it counts under; one nobody knows the state of, under All alone.
fn status(l: Word) -> Option<Status> {
    Some(match l {
        Word::Awake | Word::Dozing | Word::Waking | Word::Waiting => Status::Awake,
        Word::Off | Word::Paused | Word::Stopped => Status::Stopped,
        Word::Failed | Word::Crashing | Word::Refused => Status::Failed,
        Word::Unknown => return None,
        _ => Status::Asleep,
    })
}

/// It as the counts take it (`crate::containers::Census`): what its row says.
#[must_use]
pub fn counted(s: &Shared) -> Counted {
    let v = s.words();
    Counted {
        status: status(words::look(&v)),
        held: if words::awake_now(&v) {
            u64::try_from(s.view.ram).unwrap_or(0)
        } else {
            0
        },
    }
}

/// When the engine made it, in ms; `None` while it holds none yet.
fn created(e: &EngineState, s: &Shared) -> Option<u64> {
    held(e, &s.name).map(|c| c.created_ms)
}

fn row(s: &Shared, made: Option<u64>, now: SystemTime) -> Row {
    let v = s.words();
    let look = words::look(&v);
    let using: Vec<&str> = s.users.iter().map(|u| u.stack.as_str()).collect();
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
        because: if look == Word::Waiting {
            // The column is narrow; its page says the rest.
            format!("for {}", and_list(&v.waits_for))
        } else if using.is_empty() {
            "no stack uses it".to_owned()
        } else {
            using.join(", ")
        },
        because_tone: "dim",
        awake: words::awake_now(&v),
        trouble: words::troubled(&v),
        address: s.view.address.clone(),
        on: !s.view.disabled,
        up: made
            .map(|ms| {
                let now = now
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default();
                let now = u64::try_from(now.as_millis()).unwrap_or(u64::MAX);
                doze_containers_view::format::span(now.saturating_sub(ms))
            })
            .unwrap_or_default(),
        shared: s.key(),
        ..Row::default()
    }
}

/// The group, narrowed to `chosen` and ordered as the list is; `None` when nothing is shared, or none is left.
#[must_use]
pub fn group(
    all: &[Shared],
    e: &EngineState,
    (chosen, sort): (Option<Status>, Sort),
    now: SystemTime,
) -> Option<ListGroup> {
    let mut shown: Vec<&Shared> = all
        .iter()
        .filter(|s| chosen.is_none_or(|c| status(words::look(&s.words())) == Some(c)))
        .collect();
    match sort.by {
        SortBy::Name => {}
        SortBy::Memory => shown.sort_by_key(|s| std::cmp::Reverse(s.view.ram)),
        SortBy::Created => shown.sort_by_key(|s| std::cmp::Reverse(created(e, s))),
    }
    if sort.reversed {
        shown.reverse();
    }
    let rows: Vec<Row> = shown
        .into_iter()
        .map(|s| row(s, created(e, s), now))
        .collect();
    (!rows.is_empty()).then(|| ListGroup {
        key: GROUP.to_owned(),
        title: TITLE.to_owned(),
        sub: SUB.to_owned(),
        rows,
        project: None,
    })
}

/// Puts the group first in `p`, in place of the engine's own group of the same containers: they are said once, by who
/// uses them. What the engine still holds of them with no stack left to use it and nobody running it keeps its rows,
/// under the same name, so that it can be seen and removed.
pub fn lead(
    p: &mut ListPage,
    all: &[Shared],
    e: &EngineState,
    by: (Option<Status>, Sort),
    now: SystemTime,
) {
    let theirs = engine_group();
    if all.is_empty() {
        for g in p.groups.iter_mut().filter(|g| g.key == theirs) {
            (g.key, g.title, g.sub) = (GROUP.to_owned(), TITLE.to_owned(), String::new());
        }
        return;
    }
    p.groups.retain(|g| g.key != theirs);
    if let Some(g) = group(all, e, by, now) {
        p.groups.insert(0, g);
    }
}

/// The group with why the record of them cannot be read, in place of its rows: nothing is said of what is not known.
pub fn unread(p: &mut ListPage, why: &str) {
    p.groups.retain(|g| g.key != GROUP);
    p.groups.insert(
        0,
        ListGroup {
            key: GROUP.to_owned(),
            title: TITLE.to_owned(),
            sub: why.to_owned(),
            rows: Vec::new(),
            project: None,
        },
    );
}

/// The key the engine's list has their group under.
fn engine_group() -> String {
    crate::containers::project::key(&GroupKind::Stack(doze_projects::shared::NAME.to_owned()))
}

/// The engine's name of the shared container `name`: whose kept log its page reads.
#[must_use]
pub fn engine_name(e: &EngineState, name: &str) -> Option<String> {
    held(e, name).map(|c| c.name.clone())
}

fn held<'a>(e: &'a EngineState, name: &str) -> Option<&'a doze_containers_view::Container> {
    e.containers.iter().find(|c| {
        doze_containers_view::verbs::stack_of(c)
            .is_some_and(|(s, b)| s == doze_projects::shared::NAME && b == name)
    })
}
