//! What a person can ask of a container or of the engine from a search box (storyboard app-13): the verb, its
//! label, a note, and the terminal's way of doing the same, typed through the front door in use (`doze containers
//! logs blog-db-1` in the app; `dzc …` alone).

use crate::container::GroupKind;
use crate::format::{count, seconds};
use crate::invocation::Invocation;
use doze_containers_proto::control::{ContainerPhase, ContainerView, EngineView, VmPhase};

/// What a command does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    /// Open its page.
    Open,
    /// Open its output (the kept log: this wakes nothing).
    Logs,
    /// `container.start` on a sleeping container.
    Wake,
    /// `container.start` on a stopped one.
    Start,
    /// `container.sleep`: an awake one a connection wakes again (`page::can_sleep`); `sleep NAME` in the terminal.
    Sleep,
    /// `container.stop`.
    Stop,
    /// Open its page's Shell tab.
    Shell,
    /// Copy this: the address as shown, a web address with its scheme.
    CopyAddress(String),
    /// `engine.wake`.
    WakeEngine,
    /// `engine.stop`: asks first while containers run.
    SleepEngine,
}

/// One command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// What it does.
    pub what: What,
    /// The container it is about; empty for the engine.
    pub target: String,
    /// The glyph before it.
    pub glyph: &'static str,
    /// `Logs of blog-db-1`.
    pub label: String,
    /// `container · blog · asleep`, `usually 0.7 s`, `wakes it`.
    pub note: String,
    /// `doze containers logs blog-db-1`; empty when the terminal has no one line for it.
    pub cli: String,
    /// Whether it asks before it acts.
    pub asks: bool,
}

/// `container · blog · asleep`: what it is, where it belongs, how it is.
#[must_use]
pub fn about(c: &ContainerView) -> String {
    let state = crate::ending::state(c);
    match GroupKind::of(c) {
        GroupKind::OnTheirOwn => format!("container · {state}"),
        GroupKind::Compose(n) | GroupKind::Stack(n) => format!("container · {n} · {state}"),
    }
}

fn usually(engine: Option<&EngineView>) -> String {
    engine
        .and_then(|e| e.connect_wakes_in_ms)
        .map(|ms| format!("usually {}", seconds(ms)))
        .unwrap_or_default()
}

fn cmd(name: &str, what: What, glyph: &'static str, parts: [String; 3]) -> Command {
    let [label, note, cli] = parts;
    Command {
        what,
        target: name.to_owned(),
        glyph,
        label,
        note,
        cli,
        asks: false,
    }
}

/// Its state's verb: wake a sleeping one, start a stopped one, stop one that is up.
fn power(c: &ContainerView, engine: Option<&EngineView>, inv: &Invocation) -> Command {
    let name = &c.name;
    let start = inv.cmd(&format!("start {name}"));
    match c.phase {
        ContainerPhase::Asleep => {
            // A stack's is woken by its stack's daemon: the terminal's way is the stack's own.
            let wake =
                crate::stack::route(c, crate::stack::StackVerb::Wake).map_or(start, |r| r.cmd());
            cmd(
                name,
                What::Wake,
                "↑",
                [format!("Wake {name}"), usually(engine), wake],
            )
        }
        ContainerPhase::Created | ContainerPhase::Exited => cmd(
            name,
            What::Start,
            "↑",
            [format!("Start {name}"), String::new(), start],
        ),
        _ => cmd(
            name,
            What::Stop,
            "↓",
            [
                format!("Stop {name}"),
                "stopped, it does not wake on a connection".to_owned(),
                inv.cmd(&format!("stop {name}")),
            ],
        ),
    }
}

/// The commands of one container, the likeliest first; `inv` is how the terminal's command is typed, `fronted`: a doze
/// program holds the front door here.
#[must_use]
pub fn of_container(
    c: &ContainerView,
    engine: Option<&EngineView>,
    inv: &Invocation,
    fronted: bool,
) -> Vec<Command> {
    let name = &c.name;
    let cmd = |what, glyph, label: String, note: String, cli: String| {
        cmd(name, what, glyph, [label, note, cli])
    };
    let mut out = vec![power(c, engine, inv)];
    if crate::page::can_sleep(c, fronted) {
        out.push(cmd(
            What::Sleep,
            "↓",
            format!("Sleep {name}"),
            "frees its memory; a connection wakes it".to_owned(),
            crate::stack::route(c, crate::stack::StackVerb::Sleep)
                .map_or_else(|| inv.cmd(&format!("sleep {name}")), |r| r.cmd()),
        ));
    }
    out.push(cmd(
        What::Logs,
        "≡",
        format!("Logs of {name}"),
        about(c),
        inv.cmd(&format!("logs {name}")),
    ));
    if !matches!(c.phase, ContainerPhase::Created | ContainerPhase::Exited) {
        let note = if c.phase == ContainerPhase::Asleep {
            "wakes it"
        } else {
            ""
        };
        out.push(cmd(
            What::Shell,
            "›",
            format!("Shell in {name}"),
            note.to_owned(),
            inv.cmd(&format!("exec -it {name} sh")),
        ));
    }
    if let Some(a) = crate::address::of(c, fronted) {
        out.push(cmd(
            What::CopyAddress(a.copy.clone()),
            "⎘",
            format!("Copy the address of {name}"),
            a.shown,
            String::new(),
        ));
    }
    out.push(cmd(
        What::Open,
        "→",
        format!("Open {name}"),
        about(c),
        String::new(),
    ));
    out
}

/// The engine's command: sleep it while it is up (saying how many containers that stops), wake it while it
/// sleeps. `inv` is how the terminal's command is typed.
#[must_use]
pub fn of_engine(e: &EngineView, inv: &Invocation) -> Option<Command> {
    let cmd = |what, glyph, label: &str, note: String, cli: &str, asks| Command {
        what,
        target: String::new(),
        glyph,
        label: label.to_owned(),
        note,
        cli: inv.cmd(cli),
        asks,
    };
    match e.vm {
        VmPhase::Awake => Some(cmd(
            What::SleepEngine,
            "↓",
            "Sleep the containers engine",
            if e.running > 0 {
                format!(
                    "stops {}",
                    count(e.running as usize, "container", "containers")
                )
            } else {
                String::new()
            },
            "sleep",
            e.running > 0,
        )),
        VmPhase::Asleep | VmPhase::Failed => Some(cmd(
            What::WakeEngine,
            "↑",
            "Wake the containers engine",
            e.wakes_in_ms
                .map(|ms| format!("usually {}", seconds(ms)))
                .unwrap_or_default(),
            "wake",
            false,
        )),
        VmPhase::Waking | VmPhase::Stopping => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
    use super::*;
    use crate::container::COMPOSE_PROJECT;
    use crate::container::tests::container;
    use doze_runspec::{HostPort, PortMapping, Protocol};
    use serde_json::json;

    fn engine(vm: &str, running: u32) -> EngineView {
        serde_json::from_value(json!({
            "vm": vm, "running": running, "version": "0.1.2",
            "connect_wakes_in_ms": 702, "wakes_in_ms": 431
        }))
        .unwrap()
    }

    /// Storyboard app-13.
    #[test]
    fn a_sleeping_container_answers_the_verbs_a_module_does_with_its_own_commands() {
        let mut db = container("blog-db-1", ContainerPhase::Asleep);
        db.image = "postgres:17".into();
        db.request
            .labels
            .insert(COMPOSE_PROJECT.into(), "blog".into());
        db.request.ports.push(PortMapping {
            host_ip: None,
            host_port: HostPort::Fixed(5432),
            container_port: 5432,
            protocol: Protocol::Tcp,
        });
        let e = engine("asleep", 0);
        let got: Vec<(String, String, String)> =
            of_container(&db, Some(&e), &Invocation::DOZE, true)
                .into_iter()
                .map(|c| (c.label, c.note, c.cli))
                .collect();
        let want = [
            (
                "Wake blog-db-1",
                "usually 0.7 s",
                "doze containers start blog-db-1",
            ),
            (
                "Logs of blog-db-1",
                "container · blog · asleep",
                "doze containers logs blog-db-1",
            ),
            (
                "Shell in blog-db-1",
                "wakes it",
                "doze containers exec -it blog-db-1 sh",
            ),
            ("Copy the address of blog-db-1", "localhost:5432", ""),
            ("Open blog-db-1", "container · blog · asleep", ""),
        ];
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            assert_eq!((g.0.as_str(), g.1.as_str(), g.2.as_str()), w);
        }
    }

    #[test]
    fn an_awake_one_can_be_stopped_and_a_stopped_one_started() {
        let up = container("happy_kare", ContainerPhase::Running);
        let got = of_container(&up, None, &Invocation::DZC, true);
        assert_eq!(got[0].what, What::Stop);
        assert_eq!(got[1].note, "container · awake");
        assert_eq!(
            got[2].note, "",
            "a shell in an awake container wakes nothing"
        );
        assert!(
            got.iter().all(|c| c.what != What::Sleep),
            "nothing would wake it: no Sleep"
        );
        let down = container("job", ContainerPhase::Exited);
        let got = of_container(&down, None, &Invocation::DZC, true);
        assert_eq!(
            (got[0].what.clone(), got[0].label.as_str()),
            (What::Start, "Start job")
        );
        assert!(got.iter().all(|c| c.what != What::Shell));
    }

    #[test]
    fn an_awake_one_a_connection_wakes_can_be_put_to_sleep_a_stacks_the_stacks_way() {
        let mut up = container("web", ContainerPhase::Running);
        up.request.ports.push(PortMapping {
            host_ip: None,
            host_port: HostPort::Fixed(8080),
            container_port: 80,
            protocol: Protocol::Tcp,
        });
        let got = of_container(&up, None, &Invocation::DOZE, true);
        assert_eq!(
            (got[0].what.clone(), got[1].what.clone()),
            (What::Stop, What::Sleep)
        );
        assert_eq!(
            (got[1].label.as_str(), got[1].cli.as_str()),
            ("Sleep web", "doze containers sleep web"),
            "the terminal's own line beside it"
        );
        up.stack = Some("shop".into());
        up.request
            .labels
            .insert(crate::verbs::BLOCK_LABEL.into(), "web".into());
        let got = of_container(&up, None, &Invocation::DOZE, true);
        assert_eq!(
            (got[1].what.clone(), got[1].cli.as_str()),
            (What::Sleep, "doze sleep web   (in shop)"),
            "a stack's: asked of its stack, so the stack's command"
        );
        up.phase = ContainerPhase::Asleep;
        let got = of_container(&up, None, &Invocation::DOZE, true);
        assert_eq!(
            (got[0].what.clone(), got[0].cli.as_str()),
            (What::Wake, "doze wake web   (in shop)")
        );
    }

    #[test]
    fn the_engine_sleeps_or_wakes_and_says_what_a_sleep_stops() {
        let sleep = of_engine(&engine("awake", 4), &Invocation::DOZE).unwrap();
        assert_eq!(
            (
                sleep.label.as_str(),
                sleep.note.as_str(),
                sleep.cli.as_str(),
                sleep.asks
            ),
            (
                "Sleep the containers engine",
                "stops 4 containers",
                "doze containers sleep",
                true
            )
        );
        let empty = of_engine(&engine("awake", 0), &Invocation::DZC).unwrap();
        assert_eq!(
            (empty.note.as_str(), empty.cli.as_str(), empty.asks),
            ("", "dzc sleep", false)
        );
        let wake = of_engine(&engine("asleep", 0), &Invocation::DOZE).unwrap();
        assert_eq!(
            (wake.what, wake.note.as_str()),
            (What::WakeEngine, "usually 0.4 s")
        );
        assert_eq!(of_engine(&engine("waking", 0), &Invocation::DOZE), None);
    }
}
