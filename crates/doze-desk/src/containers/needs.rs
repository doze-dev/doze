//! Needs you for containers: the engine's notices as the items the bell already lists, and
//! what is worth doing, in the same words a module's or an app's trouble gets.

use std::time::{Duration, UNIX_EPOCH};

use doze_containers_view::{Invocation, Os, container::GroupKind, needs, worth};

use super::ask::{Ask, KEY};
use super::state::EngineState;
use super::tab::host_arch;
use crate::attention::{Fix, FixKind, Item, Place};

fn place(instance: &str, section: &'static str) -> Place {
    Place {
        key: KEY.to_owned(),
        page: KEY,
        instance: instance.to_owned(),
        section,
    }
}

fn engine_fix(label: &str, ask: Ask, target: &str) -> Fix {
    let mut f = Fix::new(label, FixKind::Engine).verb(ask.word());
    f.text = target.to_owned();
    f
}

fn fix(a: &needs::Action) -> Fix {
    match a {
        needs::Action::Stop(name) => engine_fix(a.label(), Ask::Stop, name),
        needs::Action::Start(name) => engine_fix(a.label(), Ask::Start, name).primary(),
        needs::Action::TryAgain => engine_fix(a.label(), Ask::WakeEngine, "").primary(),
        needs::Action::Logs(_) | needs::Action::EngineLog => Fix::new(a.label(), FixKind::Show),
        needs::Action::EndMachine => {
            let mut f = Fix::new(a.label(), FixKind::Copy).primary();
            f.text = a.command(&Invocation::DOZE).unwrap_or_default();
            f
        }
        needs::Action::Dismiss => Fix::new(a.label(), FixKind::Dismiss),
    }
}

/// What the virtual machine of another version means, short enough for the bell.
const OTHER_MACHINE: &str =
    "Its repairs hold once the engine has started anew. That stops the containers that run.";

/// The whole of it, for the engine's page: the commands in their order, as the app's reader types them.
pub(super) fn other_machine(e: &EngineState) -> String {
    let said = needs::items(&e.notices, &e.containers);
    let it = said.iter().find(|i| i.kind == needs::Kind::OtherMachine);
    it.and_then(|i| Some((i, i.way_on(&Invocation::DOZE)?.plain())))
        .map_or_else(String::new, |(i, way)| {
            format!("{}. {OTHER_MACHINE} To do it now: {way}.", i.title)
        })
}

fn broken(i: &needs::Item, e: &EngineState) -> Item {
    let about = e.containers.iter().find(|c| c.id == i.subject);
    let name = about.map(|c| c.name.clone()).unwrap_or_default();
    let section = match i.kind {
        needs::Kind::KeepsExiting => "logs",
        needs::Kind::WakeFailed | needs::Kind::OtherMachine => "engine",
        needs::Kind::PullFailed => "images",
        needs::Kind::PortTaken | needs::Kind::Other => "",
    };
    let detail = match i.hint.as_ref() {
        // The command is on the button, and what to start after it on the engine's page.
        _ if i.kind == needs::Kind::OtherMachine => OTHER_MACHINE.to_owned(),
        Some(hint) if !i.detail.is_empty() => format!("{} · {hint}", i.detail),
        Some(hint) => hint.clone(),
        None => i.detail.clone(),
    };
    Item {
        id: format!("containers:{:?}:{}", i.kind, i.subject),
        print: format!("{}|{detail}", i.title),
        // Nothing is broken while the machine of another version runs.
        red: i.kind != needs::Kind::OtherMachine,
        kind: "container",
        key: KEY.to_owned(),
        stack: about
            .and_then(|c| match GroupKind::of(c) {
                GroupKind::Stack(s) => Some(s),
                GroupKind::Compose(_) | GroupKind::OnTheirOwn => None,
            })
            .unwrap_or_default(),
        instance: name.clone(),
        title: i.title.clone(),
        detail,
        fixes: i.actions.iter().map(fix).collect(),
        show: Some(place(&name, section)),
        since: Some(UNIX_EPOCH + Duration::from_millis(i.since_ms)),
        ..Item::default()
    }
}

/// The engine runs and does not answer since `since_ms`.
fn hangs(since_ms: u64) -> Item {
    let mut copy = Fix::new("Copy the command", FixKind::Copy).primary();
    copy.text = doze_containers_view::Invocation::DOZE.cmd("doctor");
    Item {
        id: "containers:hangs".to_owned(),
        // Each time it stops answering is another one.
        print: since_ms.to_string(),
        red: true,
        kind: "container",
        key: KEY.to_owned(),
        title: "The containers engine runs but does not answer".to_owned(),
        detail: format!("{} says why and what ends it", copy.text),
        fixes: vec![copy],
        show: Some(place("", "engine")),
        since: Some(UNIX_EPOCH + Duration::from_millis(since_ms)),
        ..Item::default()
    }
}

fn worth_doing(w: &worth::Item) -> Item {
    Item {
        id: format!("containers:{}", w.id),
        print: format!("{}|{}", w.title, w.detail),
        kind: "container",
        key: KEY.to_owned(),
        title: w.title.clone(),
        detail: w.detail.clone(),
        fixes: w
            .actions
            .iter()
            .map(|a| match a {
                worth::Do::SeeTheList => Fix::new(a.label(), FixKind::Show),
                worth::Do::CleanUp => engine_fix(a.label(), Ask::Clean, ""),
                worth::Do::Dismiss => Fix::new(a.label(), FixKind::Dismiss),
            })
            .collect(),
        show: Some(place("", "images")),
        ..Item::default()
    }
}

/// The containers' items as of `now_ms`: what the engine says is broken (red), then what is worth doing.
#[must_use]
pub fn items(e: &EngineState, now_ms: u64) -> Vec<Item> {
    items_on(e, host_arch(), Os::here(), now_ms)
}

/// [`items`] as a machine of `arch` running `os` would list them (an image built for another architecture
/// "runs translated" there).
#[must_use]
pub(super) fn items_on(e: &EngineState, arch: &str, os: Os, now_ms: u64) -> Vec<Item> {
    let mut out: Vec<Item> = e.hangs_since.map(hangs).into_iter().collect();
    let said = needs::items(&e.notices, &e.containers);
    out.extend(said.iter().map(|i| broken(i, e)));
    out.extend(
        worth::items(&e.images, e.clean_up().as_ref(), arch, os, now_ms)
            .iter()
            .map(worth_doing),
    );
    out
}

/// The id of the item that says docker points at another engine.
pub const DOCKER_ITEM: &str = "containers:docker";

/// docker points at another engine (Colima, Docker Desktop, OrbStack, …): an amber item, with the status line's
/// words and its fix (the Engine page's Docker card, which points docker here), and the shell line to copy. Nothing
/// when docker reaches Doze, is not installed, or points nowhere (Doze runs containers itself).
#[must_use]
pub fn docker_item(d: &doze_containers_view::docker::Docker) -> Option<Item> {
    if !super::status::docker_matters(d) {
        return None;
    }
    let said = super::status::docker(d);
    if said.calm {
        return None;
    }
    // A holder doze cannot name reads as "another program" in a sentence of its own.
    let other = match d.default_socket.holder {
        doze_containers_view::docker::Holder::Unknown => "another program",
        h => h.name(),
    };
    let mut copy = Fix::new("Copy the shell line", FixKind::Copy);
    copy.text = format!(
        "eval \"$({})\"",
        doze_containers_view::Invocation::DOZE.cmd("shell-init")
    );
    Some(Item {
        id: DOCKER_ITEM.to_owned(),
        print: said.text.clone(),
        kind: "docker",
        key: KEY.to_owned(),
        title: format!("docker points at {other}, not Doze"),
        detail: format!(
            "docker commands in a terminal go to {other}, so their containers do not sleep or get .doze names. \
             Nothing is uninstalled."
        ),
        fixes: vec![
            Fix::new(
                said.fix.map_or("Show how", super::status::Fix::label),
                FixKind::Show,
            )
            .primary(),
            copy,
        ],
        show: Some(place("", "engine")),
        ..Item::default()
    })
}

#[cfg(test)]
#[path = "needs_tests.rs"]
mod tests;
