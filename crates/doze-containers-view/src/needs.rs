//! What needs the person: the engine's notices (a container keeps exiting, a port is taken, a pull or a wake
//! failed) as items every surface lists the same way. The engine writes each sentence and says its kind; here it
//! becomes a title and a detail, the container's name where the notice names its id, and what a person can do.

use crate::invocation::Invocation;
use crate::text::Line;
use crate::{Container, activation};
use doze_containers_proto::control::{EngineView, NeedsYouView, VmPhase};
use doze_order::Order;

/// The conditions the engine reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A container exited with a failure three times within a minute.
    KeepsExiting,
    /// A start could not have a published port.
    PortTaken,
    /// A pull failed at the registry or on the disk.
    PullFailed,
    /// A wake of the VM failed.
    WakeFailed,
    /// The virtual machine that runs is still that of another version of the engine.
    OtherMachine,
    /// A notice of a kind this does not know (a newer engine's, or an older one's with none): said as written.
    Other,
}

impl Kind {
    /// The kind a notice's word names.
    #[must_use]
    pub fn of(word: &str) -> Kind {
        match word {
            "container-keeps-exiting" => Kind::KeepsExiting,
            "port-taken" => Kind::PortTaken,
            "pull-failed" => Kind::PullFailed,
            "wake-failed" => Kind::WakeFailed,
            "other-machine" => Kind::OtherMachine,
            _ => Kind::Other,
        }
    }
}

/// What a person can do about an item. A surface draws each as a button, a key or a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// The container's output (`logs <name>`).
    Logs(String),
    /// Stop the container (`stop <name>`).
    Stop(String),
    /// Start the container again, once the port is free (`start <name>`).
    Start(String),
    /// The engine's own log.
    EngineLog,
    /// Wake the engine again: a person choosing to; nothing tries again by itself.
    TryAgain,
    /// Put the engine to sleep, which ends its virtual machine: every container stops.
    EndMachine,
    /// Put the item away.
    Dismiss,
}

impl Action {
    /// The command that does it, for a surface with a prompt.
    #[must_use]
    pub fn command(&self, inv: &Invocation) -> Option<String> {
        match self {
            Action::Logs(name) => Some(inv.cmd(&format!("logs {name}"))),
            Action::Stop(name) => Some(inv.cmd(&format!("stop {name}"))),
            Action::Start(name) => Some(inv.cmd(&format!("start {name}"))),
            Action::EngineLog => Some(inv.cmd("engine logs -n 40")),
            Action::TryAgain => Some(inv.cmd("wake")),
            Action::EndMachine => Some(inv.cmd("sleep --force")),
            Action::Dismiss => None,
        }
    }

    /// The word on its button.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Action::Logs(_) => "Logs",
            Action::Stop(_) => "Stop",
            Action::Start(_) => "Start",
            Action::EngineLog => "Engine log",
            Action::TryAgain => "Try again",
            Action::EndMachine => "Copy the command",
            Action::Dismiss => "Dismiss",
        }
    }
}

/// One item of "Needs you".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Which condition.
    pub kind: Kind,
    /// What it is about, as the engine keyed it (a container's id, a reference, empty for the engine).
    pub subject: String,
    /// `blog-api-1 keeps exiting`.
    pub title: String,
    /// `exit code 1, 3 times in 40 s`.
    pub detail: String,
    /// What the engine says to do about it, when it says.
    pub hint: Option<String>,
    /// When it began: milliseconds since the Unix epoch.
    pub since_ms: u64,
    /// What a person can do.
    pub actions: Vec<Action>,
}

/// The title of a notice that comes without a sentence: its kind is a word for programs, never shown.
const NO_WORDS: &str = "The engine needs you and does not say what for";

impl Item {
    /// What it is, on one line: the title, and the detail after a colon.
    #[must_use]
    pub fn said(&self) -> String {
        let whole = match self.detail.as_str() {
            "" => self.title.clone(),
            // Where `split` parted it.
            detail if self.kind == Kind::WakeFailed => format!("{}, {detail}", self.title),
            detail => format!("{}: {detail}", self.title),
        };
        whole.replace('\n', " ")
    }

    /// The way on, for a surface with a prompt: what the engine says to do, and the command that does it or shows more.
    #[must_use]
    pub fn way_on(&self, inv: &Invocation) -> Option<Line> {
        if self.kind == Kind::OtherMachine {
            // The engine names `dzc` in its own hint, whoever asks.
            let (sleep, start) = (inv.cmd("sleep --force"), activation::start_again(inv));
            return Some(Line::new().cool(sleep).text(format!(", then {start}")));
        }
        let hint = self.hint.as_ref().map(|h| h.replace('\n', " "));
        let command = self.actions.iter().find_map(|a| a.command(inv));
        match (hint, command) {
            (Some(hint), Some(command)) => Some(Line::of(format!("{hint} · ")).cool(command)),
            (Some(hint), None) => Some(Line::of(hint)),
            (None, command) => command.map(|c| Line::new().cool(c)),
        }
    }
}

/// The engine's sentence as a title and a detail: `blog-api-1 keeps exiting: exit code 1, 3 times in 40 s` at
/// its first colon; the wake's (`The containers engine could not wake, at boot: …`) at its comma.
fn split(kind: Kind, message: &str) -> (String, String) {
    let cut = match kind {
        Kind::WakeFailed => message
            .split_once(", ")
            .or_else(|| message.split_once(": ")),
        _ => message.split_once(": "),
    };
    match cut {
        Some((title, detail)) => (title.to_owned(), detail.to_owned()),
        None => (message.to_owned(), String::new()),
    }
}

/// The item of a notice that stands. `containers` names the container a notice is about.
#[must_use]
pub fn item(n: &NeedsYouView, containers: &[Container]) -> Item {
    let kind = Kind::of(&n.kind);
    let silent = n.fault.message.trim().is_empty();
    let (title, detail) = match silent {
        true => (NO_WORDS.to_owned(), String::new()),
        false => split(kind, &n.fault.message),
    };
    let name = || {
        containers
            .iter()
            .find(|c| c.id == n.subject)
            .map_or_else(|| n.subject.chars().take(12).collect(), |c| c.name.clone())
    };
    let actions = match kind {
        Kind::KeepsExiting => vec![Action::Logs(name()), Action::Stop(name())],
        Kind::PortTaken => vec![Action::Start(name())],
        Kind::WakeFailed => vec![Action::EngineLog, Action::TryAgain],
        Kind::OtherMachine => vec![Action::EndMachine],
        Kind::Other if silent => vec![Action::EngineLog, Action::Dismiss],
        Kind::PullFailed | Kind::Other => vec![Action::Dismiss],
    };
    Item {
        kind,
        subject: n.subject.clone(),
        title,
        detail,
        hint: n.fault.hint.clone(),
        since_ms: n.since_ms,
        actions,
    }
}

/// What stands after `notice`: a notice replaces the one of its kind and subject (the count of a container that
/// keeps exiting moves), and one that says the condition ended takes it back. `standing` starts as the engine
/// view's `needs_you`; each `needs-you` event is applied in order.
pub fn apply(standing: &mut Vec<NeedsYouView>, notice: NeedsYouView) {
    standing.retain(|n| !(n.kind == notice.kind && n.subject == notice.subject));
    if !notice.cleared {
        standing.push(notice);
    }
}

/// The items to say beside the engine's state: all that stands, without the wake that failed while the state says it.
#[must_use]
pub fn beside_the_state(v: &EngineView, containers: &[Container]) -> Vec<Item> {
    let mut out = items(&v.needs_you, containers);
    out.retain(|i| i.kind != Kind::WakeFailed || v.vm != VmPhase::Failed);
    out
}

/// The items of what stands, oldest first.
#[must_use]
pub fn items(standing: &[NeedsYouView], containers: &[Container]) -> Vec<Item> {
    let mut out: Vec<Item> = standing
        .iter()
        .filter(|n| !n.cleared)
        .map(|n| item(n, containers))
        .collect();
    out.order_by_key(|i| i.since_ms);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container::tests::container;
    use doze_containers_proto::control::ContainerPhase;
    use doze_containers_proto::{ErrorCode, Fault};
    use std::collections::BTreeMap;

    fn notice(kind: &str, subject: &str, message: &str, since_ms: u64) -> NeedsYouView {
        NeedsYouView {
            fault: Fault::new(ErrorCode::Host, message),
            kind: kind.into(),
            subject: subject.into(),
            cleared: false,
            since_ms,
            details: BTreeMap::new(),
        }
    }

    const OTHER: &str = "The virtual machine is still that of 0.1.11, and the engine is 0.1.13: what 0.1.13 repairs in \
                         it holds once it has started anew";

    /// "Needs you", broken now: the engine's four sentences as items.
    #[test]
    fn each_condition_is_an_item_with_its_title_detail_and_what_to_do() {
        let api = container("blog-api-1", ContainerPhase::Exited);
        let search = container("search", ContainerPhase::Created);
        let all = [api.clone(), search.clone()];
        let standing = [
            notice(
                "container-keeps-exiting",
                &api.id,
                "blog-api-1 keeps exiting: exit code 1, 3 times in 40 s",
                1,
            ),
            notice(
                "port-taken",
                &search.id,
                "search did not start: port 7700 is taken by pid 812 (meilisearch)",
                2,
            ),
            notice(
                "wake-failed",
                "",
                "The containers engine could not wake, at boot: the data folder is not on an APFS disk",
                3,
            ),
            notice(
                "pull-failed",
                "legacy/billing:5",
                "Pulling legacy/billing:5 failed: the registry wants a login",
                4,
            ),
        ];
        let got: Vec<(String, String, Vec<&str>)> = items(&standing, &all)
            .iter()
            .map(|i| {
                (
                    i.title.clone(),
                    i.detail.clone(),
                    i.actions.iter().map(Action::label).collect(),
                )
            })
            .collect();
        let want = [
            (
                "blog-api-1 keeps exiting",
                "exit code 1, 3 times in 40 s",
                vec!["Logs", "Stop"],
            ),
            (
                "search did not start",
                "port 7700 is taken by pid 812 (meilisearch)",
                vec!["Start"],
            ),
            (
                "The containers engine could not wake",
                "at boot: the data folder is not on an APFS disk",
                vec!["Engine log", "Try again"],
            ),
            (
                "Pulling legacy/billing:5 failed",
                "the registry wants a login",
                vec!["Dismiss"],
            ),
        ];
        for (g, w) in got.iter().zip(want) {
            assert_eq!((g.0.as_str(), g.1.as_str(), &g.2), (w.0, w.1, &w.2));
        }
    }

    #[test]
    fn an_action_is_a_command_a_person_can_type() {
        let api = container("blog-api-1", ContainerPhase::Exited);
        let n = notice(
            "container-keeps-exiting",
            &api.id,
            "blog-api-1 keeps exiting: exit code 1",
            1,
        );
        let first = &item(&n, &[api]);
        assert_eq!(first.kind, Kind::KeepsExiting);
        let dzc = Invocation::DZC;
        assert_eq!(
            first.actions[0].command(&dzc).as_deref(),
            Some("dzc logs blog-api-1")
        );
        assert_eq!(Action::TryAgain.command(&dzc).as_deref(), Some("dzc wake"));
        assert_eq!(
            Action::EngineLog.command(&Invocation::DOZE).as_deref(),
            Some("doze containers engine logs -n 40")
        );
        assert_eq!(Action::Dismiss.command(&dzc), None);
    }

    /// Its hint names `dzc` for everybody: each front door says its own command instead.
    #[test]
    fn the_machine_of_another_version_is_said_with_the_commands_of_the_front_door() {
        let mut n = notice("other-machine", "", OTHER, 1);
        n.fault.hint = Some("dzc sleep --force, then start your containers again".into());
        let i = item(&n, &[]);
        assert_eq!(i.kind, Kind::OtherMachine);
        assert_eq!(
            i.title,
            "The virtual machine is still that of 0.1.11, and the engine is 0.1.13"
        );
        let way = |inv| i.way_on(&inv).unwrap().plain();
        assert_eq!(
            way(Invocation::DZC),
            "dzc sleep --force, then dzc start NAME for each container that ran, also one with --restart always \
             (doze starts those of its projects itself, when they are used)"
        );
        assert!(
            way(Invocation::DOZE)
                .starts_with("doze containers sleep --force, then doze containers start NAME")
        );
        assert!(!way(Invocation::DOZE).contains("dzc"));
    }

    #[test]
    fn a_kind_from_a_newer_engine_is_said_by_its_words_and_never_by_its_key() {
        let mut n = notice("volume-elsewhere", "pg", "pg is kept on another disk", 1);
        n.fault.hint = Some("connect the disk".into());
        let i = item(&n, &[]);
        let way = i.way_on(&Invocation::DZC).unwrap().plain();
        assert_eq!(
            (i.said().as_str(), way.as_str()),
            ("pg is kept on another disk", "connect the disk")
        );
        // One without a sentence still says something, and where more is.
        let i = item(&notice("volume-elsewhere", "pg", " ", 1), &[]);
        assert_eq!(i.said(), NO_WORDS);
        let way = i.way_on(&Invocation::DZC).unwrap().plain();
        assert_eq!(way, "dzc engine logs -n 40");
    }

    #[test]
    fn a_notice_replaces_its_own_and_one_that_ended_takes_it_back() {
        let mut standing = vec![notice(
            "port-taken",
            "abc",
            "x did not start: port 80 is taken",
            1,
        )];
        apply(
            &mut standing,
            notice(
                "container-keeps-exiting",
                "abc",
                "x keeps exiting: exit code 1, 3 times in 40 s",
                2,
            ),
        );
        apply(
            &mut standing,
            notice(
                "container-keeps-exiting",
                "abc",
                "x keeps exiting: exit code 1, 4 times in 50 s",
                2,
            ),
        );
        assert_eq!(standing.len(), 2);
        assert_eq!(
            items(&standing, &[])[1].detail,
            "exit code 1, 4 times in 50 s"
        );
        let mut ended = notice("port-taken", "abc", "", 1);
        ended.cleared = true;
        apply(&mut standing, ended);
        assert_eq!(standing.len(), 1);
        assert_eq!(standing[0].kind, "container-keeps-exiting");
        // A notice with no kind (an older engine's) is said as written, under its id cut short.
        let old = item(
            &notice("", "0123456789abcdef", "the disk is nearly full", 9),
            &[],
        );
        assert_eq!(
            (old.kind, old.title.as_str(), old.detail.as_str()),
            (Kind::Other, "the disk is nearly full", "")
        );
    }
}
