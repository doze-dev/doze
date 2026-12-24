//! The list: the containers with what Doze adds (asleep, the memory sleeping saves, the project), from the engine's
//! stored state: `container.list` never wakes the VM. `-a` adds the stopped ones. Under it: the counts, the engine
//! while everything sleeps, the last wake while it is fresh; under an empty one, what to do next.

use super::{Run, docker};
use crate::out::{Done, Outcome};
use crate::place::{Conn, Place};
use crate::render::container::Listing;
use doze_containers_view::container;
use doze_containers_view::shared;
use doze_containers_view::text::Mark;

pub(crate) fn run(x: &mut Run<'_, '_>, all: bool) -> Outcome {
    let place = Place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let every = conn.containers()?;
    let crashed = |c: &&_| container::mark(c) == Mark::CROSS;
    let failed = if all {
        0
    } else {
        every.iter().filter(crashed).count()
    };
    let (items, hidden) = container::listed(every, all);
    let engine = conn.status().ok();
    // Docker's side is said only under an empty list: it is not looked at otherwise.
    let docker = (items.is_empty() && hidden == 0).then(|| docker::facts(x, &place, false));
    Ok(Done::ok(Listing {
        items,
        hidden,
        failed,
        now_ms: x.now_ms(),
        engine,
        docker,
        // Their daemon not answering is no reason not to list what the engine has.
        shared: shared::troubles(&x.io.host.shared().unwrap_or_default()),
        inv: *x.inv,
        fronted: super::open::front_door_held(x),
        styled: x.mode.color_out && x.mode.columns.is_some(),
    }))
}
