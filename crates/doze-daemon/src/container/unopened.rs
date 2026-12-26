//! A port of a `port` block that nothing in the container opens. It holds no start, and somebody who connects to it waits
//! for nothing, so it is said once in the daemon's log when the container is up: a remark, not a failure.

use super::ContainerPlanner;
use super::engine;
use super::main_port::listens;
use super::request::{Beside, Want};
use super::truth::Seen;
use doze_containers_proto::control::ContainerView;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How long a port may take once the container is up. What the engine knows of its ports can be that old too, so one
/// that is shut then is looked at again after the same time.
const GIVEN: Duration = Duration::from_secs(10);

/// Looks at `p`, which is ready, and says which of its ports nothing opens, unless `told` says that somebody did.
pub(super) fn look(p: &ContainerPlanner, told: Arc<AtomicBool>) {
    if !p.want.beside.iter().any(|b| b.protocol.tcp()) || told.load(Ordering::Relaxed) {
        return;
    }
    let (socket, want) = (p.socket.clone(), p.want.clone());
    doze_os::task::spawn(async move {
        for last in [false, true] {
            tokio::time::sleep(GIVEN).await;
            let (at, of) = (socket.clone(), want.clone());
            let shut = super::pulling::on_its_own("look", move || shut_now(&at, &of)).await;
            let Ok(shut) = shut else { return };
            if shut.is_empty() {
                return;
            }
            if last && !told.swap(true, Ordering::Relaxed) {
                for b in &shut {
                    crate::say::say(format_args!("{}", remark(&want.block, b)));
                }
            }
        }
    });
}

/// Those that do not listen, as the engine has just looked.
fn shut_now(socket: &Path, want: &Want) -> Vec<Beside> {
    // It looks at the ports with the figures, when its last look is old.
    let _ = engine::usage(socket);
    let view = engine::found(socket, want).ok().flatten();
    view.map(|v| shut(&v, &want.beside)).unwrap_or_default()
}

/// Those of `beside` that do not listen in `v`: none of one that is not awake, or of which the engine does not say.
fn shut(v: &ContainerView, beside: &[Beside]) -> Vec<Beside> {
    if Seen::of_view(Some(v)) != Seen::Awake || v.listening.is_none() {
        return Vec::new();
    }
    let shut = |b: &&Beside| b.protocol.tcp() && !listens(v, b.inside);
    beside.iter().filter(shut).cloned().collect()
}

fn remark(block: &str, b: &Beside) -> String {
    let (port, name) = (b.inside, &b.name);
    format!(
        "{block} is up, but nothing listens on its port {port}: take port \"{name}\" out of doze.hcl, or use an image that opens it"
    )
}

#[cfg(test)]
#[path = "unopened_tests.rs"]
mod tests;
