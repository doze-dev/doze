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
use crate::not_stopped::MayRun;
use doze_containers_proto::control::ContainerView;
use doze_engine::HURRY_GRACE;
use doze_engine::events::Kind;
use doze_order::Keyed as _;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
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
/// All at once: nothing of the stack uses one any more, and an engine that hangs is waited for once. Each that the engine
/// says is down leaves `up`, whenever nobody waits any longer.
pub async fn stop_all_left(all: &[Arc<ContainerPlanner>], up: &StillUp) {
    let mut each = tokio::task::JoinSet::new();
    for p in all {
        let (p, up) = (p.clone(), up.clone());
        each.spawn(doze_os::task::boxed(async move {
            if stop(&p, || true).await {
                up.is_down(&p.want.container);
            }
        }));
    }
    while each.join_next().await.is_some() {}
}

/// What of containers a daemon that ends had, less what is known to be down, by its name (`not_stopped.rs`).
#[derive(Debug, Clone, Default)]
pub struct StillUp(Arc<Mutex<BTreeMap<String, Option<MayRun>>>>);

impl StillUp {
    /// The containers `all`, and those that each of `owners` started.
    #[must_use]
    pub(crate) fn of(all: &[Arc<ContainerPlanner>], owners: Vec<String>) -> StillUp {
        let blocks = all.iter().map(|p| {
            let name = p.want.container.clone();
            // One that this daemon never made ready is known by doze.hcl alone.
            let its = p.id().map(|id| MayRun::Container {
                name: name.clone(),
                id,
            });
            (name, its)
        });
        let owned = owners.into_iter().map(MayRun::Of);
        let all = blocks.chain(owned.map(|o| (o.name(), Some(o))));
        StillUp(Arc::new(Mutex::new(all.keyed())))
    }

    pub(super) fn is_down(&self, it: &str) {
        crate::lock(&self.0).remove(it);
    }

    fn names(&self) -> Vec<String> {
        crate::lock(&self.0).keys().cloned().collect()
    }

    /// Has `stop` stop what is in it, and then writes down in `run` what still is, for whoever stops the stack next.
    /// `socket`: where the engine answers.
    pub(crate) async fn handed_over(
        &self,
        run: &Path,
        socket: &Path,
        stop: impl Future<Output = ()>,
    ) {
        let mine = self.names();
        stop.await;
        if mine.is_empty() {
            return;
        }
        let left = crate::lock(&self.0).values().flatten().cloned().collect();
        if let Err(e) = crate::not_stopped::note(run, socket, &mine, left) {
            crate::say::say(format_args!(
                "what still runs could not be written down: {e}"
            ));
        }
    }
}

/// How long the engine has to take in the stops of [`stop_soon`] before the stack's own begins.
const HEAD_START: Duration = Duration::from_millis(500);

/// `doze down --now` from the start: each of `all` is asked to end in the engine, with [`HURRY_GRACE`] for it. Before
/// the process of the stack beside it is: that one puts the container to sleep, which takes the container's own stop time
/// and cannot be cut short any more.
pub async fn stop_soon(all: &[Arc<ContainerPlanner>]) {
    let grace = u32::try_from(HURRY_GRACE.as_secs()).ok();
    let mut each = in_the_engine(all, "stop", move |p| {
        super::engine::stop_if(&p.socket, &p.want.container, grace, |v| is_its(p, v))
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
        super::engine::kill_if(&p.socket, &p.want.container, |v| is_its(p, v))
    });
    while let Some(done) = each.join_next().await {
        if let Ok(Ok(Err(e)) | Err(e)) = done {
            crate::say::say(format_args!("{e}"));
        }
    }
}

/// `does` for each of `all` that is not another folder's, at once. Not in its turn (`ends.rs`): what has that may be the
/// stop that takes too long.
fn in_the_engine(
    all: &[Arc<ContainerPlanner>],
    what: &'static str,
    does: impl Fn(&ContainerPlanner) -> Result<(), String> + Clone + Send + 'static,
) -> tokio::task::JoinSet<Result<Result<(), String>, String>> {
    let mut each = tokio::task::JoinSet::new();
    for p in all {
        let (p, does) = (p.clone(), does.clone());
        each.spawn(doze_os::task::apart(what, move || {
            match p.is_another_folders() {
                true => Ok(()),
                false => does(&p),
            }
        }));
    }
    each
}

/// Stops the container of `p`, while that is still `wanted` (`ends.rs`) and unless it is another's (`namesake.rs`); whether
/// nothing of it is left up.
async fn stop(p: &ContainerPlanner, wanted: impl Fn() -> bool) -> bool {
    let done = p.end(wanted, stop_its).await;
    if let Err(e) = &done {
        crate::say::say(format_args!("container {}: {e}", p.want.container));
    }
    done.is_ok()
}

/// Nothing is stopped while it is not known whose it is.
fn stop_its(p: &ContainerPlanner) -> Result<(), String> {
    if p.is_another_folders() {
        return Ok(());
    }
    super::engine::stop_if(&p.socket, &p.want.container, None, |v| is_its(p, v))
}

fn is_its(p: &ContainerPlanner, v: &ContainerView) -> bool {
    p.want.container_elses(&v.request.labels).is_none()
}
