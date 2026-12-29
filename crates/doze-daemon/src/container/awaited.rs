//! What a container that takes long to be ready is still waiting for, said once in the daemon's log while it starts, where
//! `doze up` reads it: a port that nothing in the image opens is known long before the start's time is over. When its
//! program listens on another than the block's `port`, that is said sooner (`doze_engine::elsewhere`), and again as the reason
//! when its time is over.

use super::engine;
use super::main_port::Decides;
use super::request::Want;
use doze_containers_proto::control::{ContainerView, ReadyState};
use doze_engine::elsewhere::{Elsewhere, Pace, instead_of};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::time::Instant;

/// How long a start goes on before it is said what it waits for.
const AFTER: Duration = Duration::from_secs(10);

/// Comes back with what the container of `want` waits for, once there is something to say. Dropped with the wait.
pub(super) async fn watch(socket: PathBuf, want: Want, pace: Pace) -> String {
    let decides = Decides::of(&want);
    let began = Instant::now();
    let mut elsewhere = its_port(&want).map(|port| (port, Elsewhere::new(port, pace)));
    loop {
        tokio::time::sleep(pace.every).await;
        let (socket, name) = (socket.clone(), want.container.clone());
        let look = move || {
            let mut c = engine::connect_within(&socket, AFTER)?;
            engine::inspect(&mut c, &name)
        };
        let Ok(Ok(Some(v))) = doze_os::task::apart("look", look).await else {
            continue;
        };
        let starting = (v.ready.as_ref()).is_some_and(|r| r.state == ReadyState::Starting);
        if let Some((port, its)) = &mut elsewhere
            && starting
            && let Some(at) = its.look(Instant::now(), &not_its_blocks(&v, &want))
        {
            let (what, fix) = where_(*port, &at);
            return format!("it {what}; {fix}");
        }
        if began.elapsed() >= AFTER
            && let Some(what) = awaited(&v, decides)
        {
            return format!("waiting for {what}");
        }
    }
}

/// Where the container of `want`, whose time is over, listens instead of on its port, and on a line of its own what to do.
/// `None`: that is not why, or not known.
pub(super) fn instead(socket: &Path, want: &Want) -> Option<String> {
    let port = its_port(want)?;
    let mut c = engine::connect_within(socket, AFTER).ok()?;
    let v = engine::inspect(&mut c, &want.container).ok()??;
    let at = instead_of(port, &not_its_blocks(&v, want));
    let (what, fix) = (!at.is_empty()).then(|| where_(port, &at))?;
    Some(format!("it {what}\nfix: {fix}"))
}

/// The port of `want` whose listening makes it ready; `None` when its block says what ready is, or it carries UDP.
fn its_port(want: &Want) -> Option<u16> {
    let said = want.ready.as_ref().is_some_and(|p| p.kind != "tcp");
    want.port.filter(|_| !said && want.protocol.tcp())
}

/// What `v` listens on, but for the ports that `port` blocks of `want` name: those are where they should be. Nothing while the
/// engine does not say, or its container does not run.
fn not_its_blocks(v: &ContainerView, want: &Want) -> Vec<u16> {
    let runs = v.phase == doze_containers_proto::control::ContainerPhase::Running;
    let list = v.listening.iter().flatten().copied();
    list.filter(|p| runs && want.beside.iter().all(|b| b.inside != *p))
        .collect()
}

/// Where a container listens instead of on `port`, and what to write.
fn where_(port: u16, at: &[u16]) -> (String, String) {
    let ports: Vec<String> = at.iter().map(u16::to_string).collect();
    let fix = match at {
        [one] => format!("write port = {one} in its block"),
        _ => "write the one its clients use as port in its block".to_owned(),
    };
    (
        format!("listens on {}, not on {port}", ports.join(", ")),
        fix,
    )
}

/// The probe in the engine's words, but for a command: a password can be in that, and this goes to the log.
fn probe_said(probe: &str) -> &str {
    match probe.starts_with("exec ") {
        true => super::ready_words::COMMAND,
        false => probe,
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
        return Some(format!("its check to pass ({})", probe_said(&r.probe)));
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
