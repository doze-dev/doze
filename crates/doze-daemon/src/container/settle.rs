//! What the engine says of a stack's container once its process is gone. `doze __container` puts it to sleep
//! (`container.sleep`): asleep in the stack is asleep in the engine, so every list says `asleep`, not `exited`, while
//! the stack's front door would wake it. Two ends are not a sleep, and here the container is stopped instead:
//!
//! | The instance                                   | The container                         |
//! |------------------------------------------------|---------------------------------------|
//! | slept (idle, or stopped while the daemon runs) | asleep (the front door wakes it)      |
//! | taken out of the run (`off`, a disabled block) | stopped (nothing wakes it)            |
//! | its daemon has stopped                         | stopped (no front door is left)       |
//!
//! The last two stop it whether it is asleep or awake: one the engine has awake with no process of the stack's (it
//! was woken behind the stack's back, `truth.rs`) must not run on with nothing to put it to sleep.
//!
//! A stop of a sleeper ends nothing (its process ended when it went to sleep): the engine only calls it stopped and
//! lets its ports go. Each step is idempotent: a container already stopped, awake or gone is left as it is.

use super::{ContainerPlanner, Containers};
use doze_engine::HURRY_GRACE;
use doze_engine::events::Kind;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

/// While the daemon runs: each container whose instance is taken out of the run is stopped once its process is
/// gone. It listens once the stack has a container. A reader that falls behind the engine's events misses the ones it
/// skipped; the daemon's end stops every one left up anyway ([`stop_all_left`]).
pub fn keep_off_stopped(
    engine: &doze_engine::Engine,
    all: &Containers,
) -> tokio::task::JoinHandle<()> {
    let (engine, all) = (engine.clone(), all.clone());
    // From before anything can be taken out of the run.
    let events = (!all.now().is_empty()).then(|| engine.events());
    doze_os::task::spawn(async move {
        let mut events = match events {
            Some(events) => events,
            None => {
                all.any().await;
                engine.events()
            }
        };
        loop {
            let ev = match events.recv().await {
                Ok(ev) => ev,
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return,
            };
            let off = || engine.get(&ev.instance).is_none_or(|i| i.off);
            if let (Kind::Sleep, true, Some(p)) = (ev.kind, off(), all.of_block(&ev.instance)) {
                stop(&p, off).await;
            }
        }
    })
}

/// At the daemon's end, once nothing of the stack runs: every one of its containers the engine still has up (asleep,
/// or awake behind the stack's back) is stopped, since no front door is left to wake it and no daemon to sleep it.
/// All at once: nothing of the stack uses one any more, and an engine that hangs is waited for once.
pub async fn stop_all_left(all: &[Arc<ContainerPlanner>]) {
    let mut each = tokio::task::JoinSet::new();
    for p in all {
        let p = p.clone();
        each.spawn(doze_os::task::boxed(async move {
            stop(&p, || true).await;
        }));
    }
    while each.join_next().await.is_some() {}
}

/// How long the engine has to take in the stops of [`stop_soon`] before the stack's own begins.
const HEAD_START: Duration = Duration::from_millis(500);

/// `doze down --now` from the start: each of `all` is asked to end in the engine, with [`HURRY_GRACE`] for it. Before
/// the process of the stack beside it is: that one puts the container to sleep, which takes the container's own stop time
/// and cannot be cut short any more.
pub async fn stop_soon(all: &[Arc<ContainerPlanner>]) {
    let grace = u32::try_from(HURRY_GRACE.as_secs()).ok();
    let mut each = in_the_engine(all, "stop", move |p| {
        super::engine::stop_within(&p.socket, &p.want.container, grace)
    });
    let ended = async { while each.join_next().await.is_some() {} };
    let _ = tokio::time::timeout(HEAD_START, ended).await;
    // Those that take longer go on; what the engine refused is asked for again once the stack is down.
    each.detach_all();
}

/// `doze down --now`: what the containers engine still has up of `all` [`HURRY_GRACE`] from now is killed there. The
/// process of the stack beside a container is killed by then, but the container has its own stop time, minutes if its block
/// says so, and the engine takes no shorter one for a stop that it has begun.
pub async fn cut_short(all: &[Arc<ContainerPlanner>]) {
    tokio::time::sleep(HURRY_GRACE).await;
    let mut each = in_the_engine(all, "kill", |p| {
        super::engine::kill_if_up(&p.socket, &p.want.container)
    });
    while let Some(done) = each.join_next().await {
        if let Ok(Ok(Err(e)) | Err(e)) = done {
            crate::say::say(format_args!("{e}"));
        }
    }
}

/// `does` for each of `all` that is this stack's, at once. Not in its turn (`ends.rs`): what has that may be the stop that
/// takes too long.
fn in_the_engine(
    all: &[Arc<ContainerPlanner>],
    what: &'static str,
    does: impl Fn(&ContainerPlanner) -> Result<(), String> + Clone + Send + 'static,
) -> tokio::task::JoinSet<Result<Result<(), String>, String>> {
    let mut each = tokio::task::JoinSet::new();
    for p in all {
        let (p, does) = (p.clone(), does.clone());
        each.spawn(doze_os::task::apart(what, move || match p.is_anothers() {
            true => Ok(()),
            false => does(&p),
        }));
    }
    each
}

/// Stops the container of `p`, while that is still `wanted` (`ends.rs`) and unless it is another's (`namesake.rs`).
async fn stop(p: &ContainerPlanner, wanted: impl Fn() -> bool) {
    let stop = |p: &ContainerPlanner| match p.is_anothers() {
        true => Ok(()),
        false => super::engine::stop_if_up(&p.socket, &p.want.container),
    };
    if let Err(e) = p.end(wanted, stop).await {
        crate::say::say(format_args!("container {}: {e}", p.want.container));
    }
}
