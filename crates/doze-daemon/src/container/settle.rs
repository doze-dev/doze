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
//! A stop of a sleeper ends nothing (its process ended when it went to sleep): the engine only calls it stopped and
//! lets its ports go. Each step is idempotent: a container already stopped, awake or gone is left as it is.

use super::ContainerPlanner;
use doze_engine::events::Kind;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;

/// While the daemon runs: each container whose instance is taken out of the run is stopped once its process is
/// gone. `None` when the stack has no container. A reader that falls behind the engine's events misses the ones it
/// skipped; the daemon's end stops every sleeper anyway ([`stop_all_asleep`]).
pub fn keep_off_stopped(
    engine: &doze_engine::Engine,
    all: &[Arc<ContainerPlanner>],
) -> Option<tokio::task::JoinHandle<()>> {
    let socket = all.first()?.socket.clone();
    let names: BTreeMap<String, String> = all
        .iter()
        .map(|p| (p.want.block.clone(), p.want.container.clone()))
        .collect();
    let mut events = engine.events();
    let engine = engine.clone();
    Some(tokio::spawn(async move {
        loop {
            let ev = match events.recv().await {
                Ok(ev) => ev,
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return,
            };
            let off = engine.get(&ev.instance).is_some_and(|i| i.off);
            if let (Kind::Sleep, true, Some(name)) = (ev.kind, off, names.get(&ev.instance)) {
                stop(socket.clone(), name.clone()).await;
            }
        }
    }))
}

/// At the daemon's end, once nothing of the stack runs: every one of its containers the engine has asleep is
/// stopped, since no front door is left to wake it.
pub async fn stop_all_asleep(all: &[Arc<ContainerPlanner>]) {
    for p in all {
        stop(p.socket.clone(), p.want.container.clone()).await;
    }
}

async fn stop(socket: PathBuf, name: String) {
    let done = tokio::task::spawn_blocking(move || {
        super::engine::stop_asleep(&socket, &name).map_err(|e| format!("container {name}: {e}"))
    })
    .await;
    if let Ok(Err(e)) = done {
        #[allow(clippy::print_stderr)] // WHY: the daemon's log is its stderr
        {
            eprintln!("doze daemon: {e}");
        }
    }
}
