//! The wake line: `woke in 431 ms for docker run · boot 210 · agent 120 · mounts 101`. A wake is known from the
//! engine's `wake` event while connected, and otherwise from what the engine keeps: the VM's `last_wake` on the
//! engine view and each container's own on its view.

use crate::format::{span, took};
use crate::invocation::Invocation;
use crate::text::Line;
use doze_containers_proto::control::{ContainerView, EventKind, Sleep, WakeView};

/// A wake is said under the list while it is this fresh, in milliseconds.
pub const FRESH_MS: u64 = 60_000;

/// The wake an event carries and the container it names, if it is one. `at_ms` is the event's time.
#[must_use]
pub fn of_event(kind: &EventKind, at_ms: u64) -> Option<(WakeView, Option<String>)> {
    match kind {
        EventKind::Wake {
            cause,
            took_ms,
            stages,
            container,
        } => Some((
            WakeView {
                cause: cause.clone(),
                took_ms: *took_ms,
                stages: stages.clone(),
                at_ms,
            },
            container.clone(),
        )),
        _ => None,
    }
}

/// A cause without the engine's framing: what was used, and the container it names (` of <id>`), if it names one.
fn parts(cause: &str) -> (&str, &str) {
    let cause = cause.strip_prefix("early, for ").unwrap_or(cause);
    let cause = cause
        .strip_prefix("a connection to ")
        .or_else(|| cause.strip_prefix("a datagram to "))
        .unwrap_or(cause);
    cause.split_once(" of ").unwrap_or((cause, ""))
}

fn named<'a>(containers: &'a [ContainerView], id: &str) -> Option<&'a ContainerView> {
    if id.is_empty() {
        return None;
    }
    containers
        .iter()
        .find(|c| c.id.starts_with(id) || c.name == id)
}

/// What asked for the wake, in a person's words, from the engine's `cause`: `a connection to :5432`,
/// `this shell`, `docker start pg`, `docker run`, `dzc wake`. `woken` is the container whose wake it is, when it
/// is a container's own (its cause does not name it). A cause this does not know is said as the engine wrote it.
#[must_use]
pub fn cause(
    cause: &str,
    woken: Option<&ContainerView>,
    containers: &[ContainerView],
    inv: &Invocation,
) -> String {
    let (what, id) = parts(cause);
    let who = || {
        woken.or_else(|| named(containers, id)).map_or_else(
            || id.chars().take(12).collect::<String>(),
            |c| c.name.clone(),
        )
    };
    let docker = |verb: &str| format!("docker {verb} {}", who()).trim_end().to_owned();
    if let Some(port) = what.strip_prefix("published port ") {
        return if port.ends_with("/udp") {
            format!("a datagram to :{port}")
        } else {
            format!("a connection to :{port}")
        };
    }
    match what {
        // A person at a terminal, or a command (a health check keeps waking a container: it must not read as a
        // person). The engine says `exec tty` when the exec had a terminal.
        "exec tty" => return "a shell opened in it".to_owned(),
        "exec" => return "a command run inside it (docker exec)".to_owned(),
        "start" => return docker("start"),
        "attach" => return docker("attach"),
        "control: engine.wake" => return inv.cmd("wake"),
        _ => {}
    }
    let Some(call) = what.strip_prefix("docker: ") else {
        return what.to_owned();
    };
    if call == "POST /containers/create" {
        return "docker run".to_owned();
    }
    match call
        .strip_prefix("POST /containers/")
        .and_then(|r| r.strip_suffix("/start"))
    {
        Some(who) => {
            let name = named(containers, who).map_or_else(
                || who.chars().take(12).collect::<String>(),
                |c| c.name.clone(),
            );
            format!("docker start {name}")
        }
        None => format!("docker ({call})"),
    }
}

/// A wake as it is shown: the whole wait the person had, and its parts when the engine had to wake too.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown<'a> {
    /// The wake whose figure is said: a container's own (the whole wait, from the use to its process), or the
    /// VM's when no container was woken.
    pub wake: &'a WakeView,
    /// The container it is the wake of, when it is one's own.
    pub woken: Option<&'a ContainerView>,
    /// The part of the wait that was the engine waking, when it slept too; the rest was the container.
    pub engine_ms: Option<u64>,
}

impl Shown<'_> {
    /// The container's part of the wait, when the engine had one too.
    #[must_use]
    pub fn container_ms(&self) -> Option<u64> {
        self.engine_ms.map(|e| self.wake.took_ms.saturating_sub(e))
    }
}

/// Whether the VM's wake `vm` is the same event as `c`'s own wake `own`: the VM's cause names the container
/// (`published port 5432 of <id>`), and the VM was ready inside the container's wait (which began `took_ms`
/// before the container was ready). Nothing else pairs them: a VM wake that names no container, or another one,
/// or lies outside that wait, is a wake of its own.
#[must_use]
pub fn same_event(vm: &WakeView, own: &WakeView, c: &ContainerView) -> bool {
    let (_, id) = parts(&vm.cause);
    let names_it = !id.is_empty() && (c.id.starts_with(id) || c.name == id);
    names_it && vm.at_ms <= own.at_ms && vm.at_ms.saturating_add(own.took_ms) >= own.at_ms
}

/// The wake to show, the same wherever it is shown (`status`, under the list, a container's page): the freshest
/// of the containers' own (each kept on its view) and the VM's. A container woken while the engine slept has
/// both; they are one event, shown as the container's whole wait with the engine's part.
#[must_use]
pub fn latest<'a>(vm: Option<&'a WakeView>, containers: &'a [ContainerView]) -> Option<Shown<'a>> {
    let own = containers
        .iter()
        .filter_map(|c| c.last_wake.as_ref().map(|w| (w, c)))
        .max_by_key(|(w, _)| w.at_ms);
    match (own, vm) {
        (Some((w, _)), Some(v)) if v.at_ms > w.at_ms => Some(of_vm(v)),
        (Some((w, c)), v) => Some(of_container(w, c, v)),
        (None, v) => v.map(of_vm),
    }
}

/// A container's own wake, with the engine's part when `vm` is the same event.
#[must_use]
pub fn of_container<'a>(
    own: &'a WakeView,
    c: &'a ContainerView,
    vm: Option<&WakeView>,
) -> Shown<'a> {
    Shown {
        wake: own,
        woken: Some(c),
        engine_ms: vm
            .filter(|v| same_event(v, own, c))
            .map(|v| v.took_ms.min(own.took_ms)),
    }
}

fn of_vm(vm: &WakeView) -> Shown<'_> {
    Shown {
        wake: vm,
        woken: None,
        engine_ms: None,
    }
}

/// `woke in 702 ms for a connection to :5432 · engine 431 ms, pg 271 ms`: the whole wait, what it was for, and
/// its parts when the engine woke too. With the engine already awake there is one part and no breakdown
/// (`woke in 271 ms for a connection to :5432`). A wake of the VM alone says its stages when `stages` is asked
/// for (`woke in 431 ms for docker run · boot 210 · agent 120 · mounts 101`).
#[must_use]
pub fn line(
    shown: &Shown<'_>,
    containers: &[ContainerView],
    inv: &Invocation,
    stages: bool,
) -> Line {
    let w = shown.wake;
    let l = Line::of(format!("woke in {} for ", took(w.took_ms))).bright(cause(
        &w.cause,
        shown.woken,
        containers,
        inv,
    ));
    if let (Some(engine), Some(own), Some(c)) = (shown.engine_ms, shown.container_ms(), shown.woken)
    {
        return l.dim(format!(
            " · engine {}, {} {}",
            took(engine),
            c.name,
            took(own)
        ));
    }
    if stages && shown.woken.is_none() && !w.stages.is_empty() {
        let said: Vec<String> = w.stages.iter().map(|(n, ms)| format!("{n} {ms}")).collect();
        return l.dim(format!(" · {}", said.join(" · ")));
    }
    l
}

/// For a wake by a connection (a surface with room for it, a container's page): when the container it woke sleeps again (`sleeps again after 5m idle`), if its
/// own rule says.
#[must_use]
pub fn sleeps_again(shown: &Shown<'_>, containers: &[ContainerView]) -> Option<String> {
    let (what, id) = parts(&shown.wake.cause);
    if !what.starts_with("published port ") {
        return None;
    }
    match shown.woken.or_else(|| named(containers, id))?.sleep {
        Sleep::After(secs) => Some(format!(
            "sleeps again after {} idle",
            span(u64::from(secs) * 1000)
        )),
        Sleep::Default | Sleep::Never => None,
    }
}

/// Whether the wake is fresh enough to say under the list.
#[must_use]
pub fn fresh(w: &WakeView, now_ms: u64) -> bool {
    now_ms.saturating_sub(w.at_ms) <= FRESH_MS
}

#[cfg(test)]
#[path = "wake_tests.rs"]
mod tests;
