//! A container's idle sleep: asked of the containers engine, which knows every command run in it and every terminal
//! attached to it, whoever opened them (`doze connect`, `docker exec`, an editor). `container.sleep` with `if_unused` puts
//! it to sleep or says what uses it; the process that ran it here is then stopped as ever (`run.rs`), and finds it asleep.
//! A person's sleep, a down, a stop and a reset do not come here: they stop it whatever uses it.
//!
//! In use, it stays awake until the engine says that a command run in it has ended, or that something else about it
//! changed (`truth_run.rs` follows its events, and may have missed some while it was not connected: that counts as one).
//! Its idle time then starts again, and it is asked again when that is up.
//!
//! An engine up to 0.1.10 passes over `if_unused` and puts it to sleep, as it always did.

use super::{ContainerPlanner, engine};
use doze_containers_proto::ErrorCode;
use doze_containers_proto::control::Op;
use doze_engine::rest::{InUse, Rest};
use doze_engine::stack::BoxFuture;
use std::path::Path;

impl Rest for ContainerPlanner {
    fn rest(&self) -> BoxFuture<'_, Option<InUse>> {
        // From before the engine is asked: a use that ends while it answers is not missed.
        let mut ended = self.uses_ended.subscribe();
        let (socket, name) = (self.socket.clone(), self.want.container.clone());
        Box::pin(async move {
            let asked = doze_os::task::apart("sleep", move || sleep_if_unused(&socket, &name));
            let by = asked.await.ok().flatten()?;
            let over = Box::pin(async move {
                let _ = ended.changed().await;
            });
            Some(InUse { by, over })
        })
    }
}

impl ContainerPlanner {
    /// A use of it may have ended.
    pub(super) fn use_ended(&self) {
        self.uses_ended.send_modify(|n| *n = n.wrapping_add(1));
    }
}

/// Asleep in the engine unless something uses it: what does. `None` for whatever else it answers, and with no engine
/// running: what follows is the stop of its process, which puts it to sleep or says why not (`run.rs`).
fn sleep_if_unused(socket: &Path, name: &str) -> Option<String> {
    if !doze_containers_client::daemon_runs(socket) {
        return None;
    }
    ask(socket, name)
}

/// [`sleep_if_unused`] past its look at whether the engine runs (the tests' seam: the scripted engine holds no lock).
pub(super) fn ask(socket: &Path, name: &str) -> Option<String> {
    let mut c = engine::connect(socket).ok()?;
    let op = Op::ContainerSleep {
        container: name.to_owned(),
        if_unused: true,
    };
    match c.call(op) {
        Err(f) if f.code == ErrorCode::InUse => Some(f.message),
        _ => None,
    }
}
