//! `unopened.rs`'s time, waited for: begun when the daemon hears that the container is up, and at its end the views are
//! sent again with what does not listen by then. From there on the engine's events alone move it (`truth_run.rs`).

use super::ContainerPlanner;
use super::main_port::listens;
use super::request::Beside;
use super::truth::Seen;
use doze_containers_proto::control::ContainerView;
use std::time::Duration;

/// How long a port may take once the container is up. What the engine knows of its ports can be that old too, so the time
/// is two of these, and the engine is asked to look again after each.
pub(super) const GIVEN: Duration = Duration::from_secs(10);

/// Those of `beside` that do not listen in `v`, by their number in the container: none when the engine does not say, and
/// never a UDP one, of which nobody can tell.
pub(super) fn shut(v: &ContainerView, beside: &[Beside]) -> Vec<u16> {
    if v.listening.is_none() {
        return Vec::new();
    }
    let shut = |b: &&Beside| b.protocol.tcp() && !listens(v, b.inside);
    beside.iter().filter(shut).map(|b| b.inside).collect()
}

/// Begins the time of `p`'s ports, when it has some, is up, and nobody waits yet.
pub(super) fn begin(engine: &doze_engine::Engine, p: &ContainerPlanner, given: Duration) {
    if !p.want.beside.iter().any(|b| b.protocol.tcp()) || p.seen() != Seen::Awake {
        return;
    }
    let Some(up) = p.unopened.begins() else {
        return;
    };
    let (engine, p) = (engine.clone(), p.clone());
    doze_os::task::spawn(async move {
        for _ in 0..2 {
            tokio::time::sleep(given).await;
            // Not up any more: asking could start an engine that sleeps.
            if !p.unopened.runs(up) {
                return;
            }
            // The engine looks at the ports with the figures, when its last look is old.
            let socket = p.socket.clone();
            let look = move || drop(super::engine::usage(&socket));
            let _ = super::pulling::on_its_own("look", look).await;
            super::truth_run::hear(&engine, &p).await;
        }
        if p.unopened.ends(up) && !p.unopened().is_empty() {
            engine.nudge();
            say(&p);
        }
    });
}

fn say(p: &ContainerPlanner) {
    if !p.unopened.to_log() {
        return;
    }
    for b in p.unopened() {
        let said = doze_control::unopened(&p.want.block, &b.name, b.inside);
        crate::say::say(format_args!("{said}"));
    }
}

#[cfg(test)]
#[path = "unopened_run_tests.rs"]
pub(super) mod tests;
