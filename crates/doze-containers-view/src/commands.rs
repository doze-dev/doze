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
    /// `container.start` on a stopped one; a doze stack's is turned on by its stack's daemon (`doze on <block>`).
    Start,
    /// `container.sleep`: an awake one a connection wakes again (`page::can_sleep`); `sleep NAME` in the terminal.
    Sleep,
    /// `container.stop`; a doze stack's is turned off by its stack's daemon (`doze off <block>`).
    Stop,
    /// Open its page's Shell tab.
    Shell,
    /// The Remove… dialog of a doze stack's container: its stack makes it again at the next `doze up`, and Turn off
    /// keeps it gone ([`crate::stack_remove`]). One of the person's own has no row for it.
    Remove,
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

/// A doze stack's container's verb, said and typed the stack's way: Turn on one it turned off (`off`) or that is
/// stopped, Turn off one that is up. `None`: no stack's, or asleep (its Wake is [`power`]'s).
fn stacks(c: &ContainerView, off: bool) -> Option<Command> {
    use crate::stack::{StackVerb, route};
    let name = &c.name;
    let stopped = matches!(c.phase, ContainerPhase::Created | ContainerPhase::Exited);
    if off || stopped {
        let r = route(c, StackVerb::On)?;
        let note = format!("back into its stack {}", r.stack);
        return Some(cmd(
            name,
            What::Start,
            "↑",
            [format!("Turn on {name}"), note, r.cmd()],
        ));
    }
    if c.phase == ContainerPhase::Asleep {
        return None;
    }
    let r = route(c, StackVerb::Off)?;
    Some(cmd(
        name,
        What::Stop,
        "↓",
        [
            format!("Turn off {name}"),
            "nothing wakes it until it is turned on".to_owned(),
            r.cmd(),
        ],
    ))
}

/// Its state's verb: wake a sleeping one, start a stopped one, stop one that is up; a doze stack's turned off and on.
fn power(c: &ContainerView, engine: Option<&EngineView>, inv: &Invocation, off: bool) -> Command {
    if let Some(s) = stacks(c, off) {
        return s;
    }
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
/// program holds the front door here; `off`: its doze stack turned it off (its daemon says so).
#[must_use]
pub fn of_container(
    c: &ContainerView,
    engine: Option<&EngineView>,
    inv: &Invocation,
    (fronted, off): (bool, bool),
) -> Vec<Command> {
    let name = &c.name;
    let cmd = |what, glyph, label: String, note: String, cli: String| {
        cmd(name, what, glyph, [label, note, cli])
    };
    let mut out = vec![power(c, engine, inv, off)];
    if crate::page::can_sleep(c, fronted) && !off {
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
    if let Some((label, note)) = crate::stack_remove::palette(c) {
        out.push(Command {
            asks: true,
            ..cmd(
                What::Remove,
                "×",
                label,
                note,
                inv.cmd(&format!("rm {name}")),
            )
        });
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
#[path = "commands_tests.rs"]
mod tests;
