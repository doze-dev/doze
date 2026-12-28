//! An instance whose address something else had when its stack came up is tried again when a person wakes something.
//! What held the port is often gone by then (they stopped it, as they were told to); without this the instance stayed
//! failed, naming a program that was no longer there, until the whole stack was brought down.

use crate::Daemon;
use doze_engine::Error;

/// What to do about a port something else has.
pub const FIX: &str =
    "stop what has it, or set another port in doze.hcl (host_port for a container), then: doze up";

/// Opens what could not be opened before, every instance of the stack: one that is woken may need another. What still
/// cannot be stays failed, with who has its address now.
pub(crate) async fn taken(d: &Daemon) {
    let Some(live) = d.inner.live.as_ref() else {
        return;
    };
    let (front, engine) = (live.front(), d.engine());
    let run_dir = engine.stack().run_dir();
    for (name, tried) in front.reopen(&run_dir).await {
        let Err(why) = tried else {
            engine.set_reachable(&name);
            opened(d, &name);
            continue;
        };
        let why = engine.explained(Error::Failed(why)).await.to_string();
        let (first, more) = why.split_once('\n').unwrap_or((why.as_str(), ""));
        let why = format!("{first}\nfix: {FIX}\n{more}");
        let why = why.trim_end().to_owned();
        // Said once while it stays the same.
        if engine.get(&name).is_some_and(|i| i.last_error != why) {
            let _ = engine.set_unreachable(&name, &why);
        }
    }
}

/// The views say where it listens, as for what was bound when the stack came up.
fn opened(d: &Daemon, name: &str) {
    let Some(live) = d.inner.live.as_ref() else {
        return;
    };
    let front = live.front();
    let mut labels = crate::write(&d.inner.labels);
    let Some(l) = labels.get_mut(name) else {
        return;
    };
    if let Some(at) = front.endpoint(name).filter(|e| !e.is_empty()) {
        l.bind.clone_from(&at);
        l.endpoint = at;
    }
    crate::ports_beside::opened(l, front, name);
    l.name_held = front.zone().held(name).unwrap_or_default();
}
