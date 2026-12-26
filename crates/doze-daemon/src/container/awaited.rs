//! What a container that takes long to be ready is still waiting for, said once in the daemon's log while it starts, where
//! `doze up` reads it: a port that nothing in the image opens is known long before the start's time is over.

use super::engine;
use super::main_port::Decides;
use doze_containers_proto::control::{ContainerView, ReadyState};
use std::path::PathBuf;
use std::time::Duration;

/// How long a start goes on before it is said, and how often it is looked for until there is something to say.
const AFTER: Duration = Duration::from_secs(10);

/// Says what container `name` (block `block`) waits for, once, and never ends before it has. Dropped with the wait.
pub(super) async fn say(socket: PathBuf, name: String, (block, decides): (String, Decides)) {
    loop {
        tokio::time::sleep(AFTER).await;
        let (socket, name) = (socket.clone(), name.clone());
        let look = move || {
            let mut c = engine::connect_within(&socket, AFTER)?;
            engine::inspect(&mut c, &name)
        };
        let view = super::pulling::on_its_own("look", look).await;
        if let Ok(Ok(Some(v))) = view
            && let Some(what) = awaited(&v, decides)
        {
            crate::say::say(format_args!("{block} is not ready yet: waiting for {what}"));
            return;
        }
    }
}

/// What it waits for, while it is starting: the port that decides, or of the ports that must all listen, those that do not.
fn awaited(v: &ContainerView, decides: Decides) -> Option<String> {
    let r = v
        .ready
        .as_ref()
        .filter(|r| r.state == ReadyState::Starting)?;
    match decides {
        Decides::Running => return None,
        Decides::Port(port) => return Some(format!("port {port} to listen")),
        Decides::Engine => {}
    }
    if !r.probe.starts_with("port") {
        return Some(format!("its check to pass ({})", r.probe));
    }
    if r.probe.contains(" or ") {
        return Some(format!("{} to listen", r.probe));
    }
    let numbers = r.probe.split(|c: char| !c.is_ascii_digit());
    let ports: Vec<u16> = numbers.filter_map(|n| n.parse().ok()).collect();
    let open = v.listening.as_deref().unwrap_or_default();
    let shut: Vec<String> = ports
        .iter()
        .filter(|p| !open.contains(p))
        .map(u16::to_string)
        .collect();
    Some(match shut.as_slice() {
        // All of them listen by now, or the engine does not say which it looks at.
        [] => format!("{} to answer", r.probe),
        [one] => format!("port {one} to listen"),
        many => format!("ports {} to listen", many.join(", ")),
    })
}

#[cfg(test)]
#[path = "awaited_tests.rs"]
mod tests;
