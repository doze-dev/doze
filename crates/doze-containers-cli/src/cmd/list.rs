//! The list: the containers with what Doze adds (asleep, the memory sleeping saves, the project), from the engine's
//! stored state: `container.list` never wakes the VM. `-a` adds the stopped ones. Under it: the counts, the engine
//! while everything sleeps, the last wake while it is fresh; under an empty one, what to do next.

use super::{Run, docker};
use crate::out::{Done, Outcome};
use crate::place::{self, Conn};
use crate::render::container::Listing;
use doze_containers_view::Container;
use doze_containers_view::Here;
use doze_containers_view::address;
use doze_containers_view::container;
use doze_containers_view::restarting;
use doze_containers_view::shared;
use doze_containers_view::text::{Line, Mark};
use doze_order::Distinct;
use std::collections::BTreeSet;

pub(crate) fn run(x: &mut Run<'_, '_>, all: bool) -> Outcome {
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let mut every = super::told(x, conn.containers()?);
    let engine = conn.status().ok();
    let notices = engine.as_ref().map_or(&[][..], |e| &e.needs_you);
    restarting::tell(&mut every, notices);
    let names: BTreeSet<String> = every.iter().map(|c| c.name.clone()).distinct();
    let crashed = |c: &&_| container::mark(c) == Mark::CROSS;
    let failed = if all {
        0
    } else {
        let gone = |c: &&_| crashed(c) && !restarting::is(c);
        every.iter().filter(gone).count()
    };
    let (items, hidden) = container::listed(every, all);
    // Their daemon not answering is no reason not to list what the engine has.
    let all_shared = x.io.host.shared().unwrap_or_default();
    let mut said: Vec<Line> = items
        .iter()
        .filter_map(|c| restarting::note(c, x.inv))
        .collect();
    said.extend(shared::troubles(&all_shared));
    said.extend(shared::not_made(&all_shared, |n| names.contains(n)));
    let here = super::open::here(x);
    said.extend(unsaid(&items, here));
    // Docker's side is said only under an empty list: it is not looked at otherwise.
    let docker = (items.is_empty() && hidden == 0).then(|| docker::facts(x, &place, false));
    Ok(Done::ok(Listing {
        items,
        hidden,
        failed,
        now_ms: x.now_ms(),
        engine,
        docker,
        said,
        inv: *x.inv,
        here,
        styled: x.mode.color_out && x.mode.columns.is_some(),
    }))
}

/// Under the list: whose address is not known here. One that is down has none for another reason: its stack is.
fn unsaid(items: &[Container], here: Here) -> Option<Line> {
    let mut all = items
        .iter()
        .filter(|c| container::is_awake(c) && address::unsaid(c, here));
    let first = &all.next()?.name;
    let who = match all.count() {
        0 => first.clone(),
        n => format!("{first} and {n} more"),
    };
    Some(Line::of(format!("{who}: {}", address::NAMES_OFF)))
}
