//! Needs you for containers (storyboard app-12): the engine's notices as the items the bell already lists, and
//! what is worth doing, in the same words a module's or an app's trouble gets.

use std::time::{Duration, UNIX_EPOCH};

use doze_containers_view::{Os, container::GroupKind, needs, worth};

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
        needs::Action::Dismiss => Fix::new(a.label(), FixKind::Dismiss),
    }
}

fn broken(i: &needs::Item, e: &EngineState) -> Item {
    let about = e.containers.iter().find(|c| c.id == i.subject);
    let name = about.map(|c| c.name.clone()).unwrap_or_default();
    let section = match i.kind {
        needs::Kind::KeepsExiting => "logs",
        needs::Kind::WakeFailed => "engine",
        needs::Kind::PullFailed => "images",
        needs::Kind::PortTaken | needs::Kind::Other => "",
    };
    let detail = match &i.hint {
        Some(hint) if !i.detail.is_empty() => format!("{} · {hint}", i.detail),
        Some(hint) => hint.clone(),
        None => i.detail.clone(),
    };
    Item {
        id: format!("containers:{:?}:{}", i.kind, i.subject),
        print: format!("{}|{detail}", i.title),
        red: true,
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
    let mut out: Vec<Item> = needs::items(&e.standing, &e.containers)
        .iter()
        .map(|i| broken(i, e))
        .collect();
    out.extend(
        worth::items(&e.images, e.clean_up().as_ref(), arch, os, now_ms)
            .iter()
            .map(worth_doing),
    );
    out
}

#[cfg(test)]
#[path = "needs_tests.rs"]
mod tests;
