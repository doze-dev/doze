//! The wake line: `woke in 431 ms for docker run · boot 210 · agent 120 · mounts 101`. A wake is known from the
//! engine's `wake` event while connected, and otherwise from what the engine keeps: the VM's `last_wake` on the
//! engine view and each container's own on its view.

use crate::Container;
use crate::format::{span, took};
use crate::invocation::Invocation;
use crate::text::Line;
use doze_containers_proto::control::{EventKind, Sleep, WakeView};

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
            client,
        } => Some((
            WakeView {
                cause: cause.clone(),
                took_ms: *took_ms,
                stages: stages.clone(),
                at_ms,
                client: client.clone(),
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

fn named<'a>(containers: &'a [Container], id: &str) -> Option<&'a Container> {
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
    woken: Option<&Container>,
    containers: &[Container],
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
        // The containers' own verbs, over the control protocol (`run`, `start`, `exec`).
        "control: container.create" => return inv.cmd("run"),
        "control: container.start" => return inv.cmd(&format!("start {}", who())),
        "control: container.exec" => return inv.cmd(&format!("exec {}", who())),
        _ => {}
    }
    let Some(call) = what.strip_prefix("docker: ") else {
        return what.to_owned();
    };
    match call {
        "POST /containers/create" => return "docker run".to_owned(),
        // A pull that woke the engine (a `docker run` wakes it at its create, before it pulls).
        "POST /images/create" => return "docker pull".to_owned(),
        _ => {}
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

/// What asked for wake `w`, as [`cause`] says it, and by the control client that asked when the engine names one
/// (`client`): the live view's wake is `the live view`, the app's `the app`, never the command line's words; the
/// command line's own engine wake is its command (`dzc wake`).
#[must_use]
pub fn said(
    w: &WakeView,
    woken: Option<&Container>,
    containers: &[Container],
    inv: &Invocation,
) -> String {
    let (what, _) = parts(&w.cause);
    match (w.client.as_deref().filter(|c| !c.is_empty()), what) {
        (Some("cli"), "control: engine.wake") | (None, _) => {
            cause(&w.cause, woken, containers, inv)
        }
        // The command line's own container verbs: its command, as typed (`dzc start pg`, `dzc run`).
        (Some("cli"), "start" | "exec" | "exec tty") => {
            let verb = if what == "start" { "start" } else { "exec" };
            let name = woken.map_or_else(String::new, |c| c.name.clone());
            inv.cmd(format!("{verb} {name}").trim_end())
        }
        (Some("cli"), "attach") => inv.cmd("run"),
        (Some(client), "control: engine.wake" | "start" | "attach") => {
            crate::who::client(client, inv)
        }
        // The same calls, by who made them: nobody typed `run` for what `doze up` makes.
        (Some(client), "control: container.create" | "control: container.start")
            if client != "cli" =>
        {
            crate::who::client(client, inv)
        }
        (Some(_), _) => cause(&w.cause, woken, containers, inv),
    }
}

/// What woke a container, cut short for a column or a tile: `a connection`, `docker start pg`, `the app`.
#[must_use]
pub fn short(w: &WakeView, c: &Container, all: &[Container], inv: &Invocation) -> String {
    let said = said(w, Some(c), all, inv);
    match said.split_once(" to :") {
        Some((what, _)) => what.to_owned(),
        None => said,
    }
}

/// A container's wake is said as the reason beside its state word for this long after it, in milliseconds
/// (`woken by a connection · 702 ms`); then the reason is the present again.
pub const JUST_WOKE_MS: u64 = 5_000;

/// The stage that is the engine's part of a container's wake (the VM waking), as the engine names it. It is
/// there only when the VM slept too.
pub const ENGINE_STAGE: &str = "engine";
/// The stage that is the container's own part, as the engine names it. Always there in a container's wake.
pub const CONTAINER_STAGE: &str = "container";

/// The short word for a stage of the VM's wake, the same three words `status -w` shows as the engine's step
/// while it wakes (`boot`, `agent`, `mounts`). The engine names a stage by what was done when it ended; a name
/// this does not know is said as the engine wrote it.
#[must_use]
pub fn step_word(stage: &str) -> &str {
    match stage {
        "helper started, sockets bound" => "boot",
        "kernel booted, agent ready" => "agent",
        "clock set, agent's list reconciled" => "mounts",
        other => other,
    }
}

fn stage(w: &WakeView, name: &str) -> Option<u64> {
    w.stages.iter().find(|(n, _)| n == name).map(|(_, ms)| *ms)
}

/// A wake as it is shown: the whole wait the person had, and its parts when the engine had to wake too.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown<'a> {
    /// The wake whose figure is said: `took_ms` is the whole wait.
    pub wake: &'a WakeView,
    /// The container it is the wake of, when it is one's own (its cause does not name it).
    pub woken: Option<&'a Container>,
}

impl Shown<'_> {
    /// The part of the wait that was the engine waking: the wake's `engine` stage, there only when the VM slept
    /// too.
    #[must_use]
    pub fn engine_ms(&self) -> Option<u64> {
        stage(self.wake, ENGINE_STAGE)
    }

    /// The container's part of the wait, when the engine had one too: the wake's `container` stage (the rest
    /// of the wait, should an engine leave the stage out).
    #[must_use]
    pub fn container_ms(&self) -> Option<u64> {
        let engine = self.engine_ms()?;
        Some(
            stage(self.wake, CONTAINER_STAGE)
                .unwrap_or_else(|| self.wake.took_ms.saturating_sub(engine)),
        )
    }
}

/// Whether `w` is the VM's part of a container's wake, told before the container's own: its cause names the
/// container a use woke (`published port 5432 of 1a2b3c4d5e6f`, `exec tty of …`, `start of …`) and it has no
/// `container` stage. The whole wait, with this as its `engine` part, follows as soon as the container runs, so
/// this is never said on its own: one wake, one figure, wherever it is shown. A cause that names a container and
/// wakes none (`files of …`, `docker cp`) is a wake of its own.
#[must_use]
pub fn pending(w: &WakeView) -> bool {
    let (what, id) = parts(&w.cause);
    let rouses = what.starts_with("published port ")
        || matches!(what, "exec" | "exec tty" | "start" | "attach");
    rouses && !id.is_empty() && stage(w, CONTAINER_STAGE).is_none()
}

/// The wake to show, the same wherever it is shown (`status`, under the list, a container's page): the freshest
/// of the containers' own (each kept on its view) and the engine's. After a container was woken while the engine
/// slept, the engine keeps that same wait (same time, same stages, the cause naming the container), so either
/// reads the same; the container's own is taken, which knows its container without a look-up. The VM's part of a
/// container's wake that has not ended yet ([`pending`]) is not shown: the wake before it is, until the whole
/// one arrives.
#[must_use]
pub fn latest<'a>(vm: Option<&'a WakeView>, containers: &'a [Container]) -> Option<Shown<'a>> {
    let vm = vm.filter(|v| !pending(v));
    let own = containers
        .iter()
        .filter_map(|c| c.last_wake.as_ref().map(|w| (w, c)))
        .max_by_key(|(w, _)| w.at_ms);
    match (own, vm) {
        (Some((w, _)), Some(v)) if v.at_ms > w.at_ms => Some(of_vm(v)),
        (Some((w, c)), _) => Some(of_container(w, c)),
        (None, v) => v.map(of_vm),
    }
}

/// A container's own wake.
#[must_use]
pub fn of_container<'a>(own: &'a WakeView, c: &'a Container) -> Shown<'a> {
    Shown {
        wake: own,
        woken: Some(c),
    }
}

/// The engine's kept wake (or one seen on the stream with no container named).
#[must_use]
pub fn of_vm(vm: &WakeView) -> Shown<'_> {
    Shown {
        wake: vm,
        woken: None,
    }
}

/// `woke in 702 ms for a connection to :5432 · engine 431 ms, pg 271 ms`: the whole wait, what it was for, and
/// its two parts when the engine woke too (the stages named `engine` and `container`; the finer stages between
/// them are not said here). With no `engine` stage there is one part and no breakdown (`woke in 271 ms for a
/// connection to :5432`). A wake of the VM alone says its own stages by their short words when `stages` is asked
/// for (`woke in 431 ms for docker run · boot 210 · agent 120 · mounts 101`).
#[must_use]
pub fn line(shown: &Shown<'_>, containers: &[Container], inv: &Invocation, stages: bool) -> Line {
    let w = shown.wake;
    let l = Line::of(format!("woke in {} for ", took(w.took_ms))).bright(said(
        w,
        shown.woken,
        containers,
        inv,
    ));
    if let (Some(engine), Some(own)) = (shown.engine_ms(), shown.container_ms()) {
        let (_, id) = parts(&w.cause);
        let name = shown.woken.or_else(|| named(containers, id)).map_or_else(
            || id.chars().take(12).collect::<String>(),
            |c| c.name.clone(),
        );
        let name = if name.is_empty() {
            "the container".to_owned()
        } else {
            name
        };
        return l.dim(format!(" · engine {}, {name} {}", took(engine), took(own)));
    }
    let own_part = stage(w, CONTAINER_STAGE).is_some();
    if stages && shown.woken.is_none() && !own_part && !w.stages.is_empty() {
        let said: Vec<String> = w
            .stages
            .iter()
            .map(|(n, ms)| format!("{} {ms}", step_word(n)))
            .collect();
        return l.dim(format!(" · {}", said.join(" · ")));
    }
    l
}

/// For a wake by a connection (a surface with room for it, a container's page): when the container it woke sleeps again (`sleeps again after 5m idle`), if its
/// own rule says.
#[must_use]
pub fn sleeps_again(shown: &Shown<'_>, containers: &[Container]) -> Option<String> {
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
