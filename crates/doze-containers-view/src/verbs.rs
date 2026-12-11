//! The containers' own verbs (`run`, `start`, `stop`, `restart`, `rm`, `pull`, `exec`): what each did, the note said
//! of a container a doze stack owns, and the refusal of a verb typed the way the engine's used to be (`stop` with no
//! container was the engine's; it is `engine stop` now).

use crate::container::{COMPOSE_PROJECT, GroupKind};
use crate::format::seconds;
use crate::invocation::Invocation;
use crate::problem::{Problem, codes};
use crate::text::Line;
use doze_containers_proto::control::{ContainerPhase, ContainerView};
use doze_display::Look;

/// The label a doze stack puts on each of its containers: the block in `doze.hcl` it was made from.
pub const BLOCK_LABEL: &str = "dev.doze.block";

/// What a verb did to one container.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Did {
    /// `start` of a stopped one, or `run`.
    Started,
    /// `start` of a sleeping one.
    Woke,
    /// `start` of one that already ran.
    WasRunning,
    /// `stop`.
    Stopped,
    /// `stop` of one that was not running.
    WasStopped,
    /// `restart`.
    Restarted,
    /// `rm`.
    Removed,
    /// `sleep NAME`: asleep now; a connection wakes it.
    Slept,
    /// `sleep NAME` of one asleep already.
    WasAsleep,
}

impl Did {
    /// The words after the name, and a document's `did`.
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            Did::Started => "started",
            Did::Woke => "woke",
            Did::WasRunning => "was already running",
            Did::Stopped => "stopped",
            Did::WasStopped => "was already stopped",
            Did::Restarted => "restarted",
            Did::Removed => "removed",
            Did::Slept => "went to sleep",
            Did::WasAsleep => "was already asleep",
        }
    }

    const fn look(self) -> Look {
        match self {
            Did::Started | Did::Woke | Did::WasRunning | Did::Restarted => Look::Awake,
            Did::Stopped | Did::WasStopped | Did::Slept | Did::WasAsleep => Look::Asleep,
            Did::Removed => Look::Off,
        }
    }
}

/// `● web started`, `● pg woke in 0.7 s`, `· web stopped`.
#[must_use]
pub fn did_line(name: &str, did: Did, took_ms: Option<u64>) -> Line {
    let look = did.look();
    let mut words = did.words().to_owned();
    if let Some(ms) = took_ms {
        words.push_str(&format!(" in {}", seconds(ms)));
    }
    Line::new()
        .span(look.tone(), look.glyph())
        .text(format!(" {name} "))
        .dim(words)
}

/// The doze stack `c` belongs to, and its block in that stack's `doze.hcl`: `None` for a container run by hand or by
/// Compose.
#[must_use]
pub fn stack_of(c: &ContainerView) -> Option<(String, String)> {
    if c.request.labels.contains_key(COMPOSE_PROJECT) {
        return None;
    }
    let GroupKind::Stack(stack) = GroupKind::of(c) else {
        return None;
    };
    let block = c
        .request
        .labels
        .get(BLOCK_LABEL)
        .cloned()
        .unwrap_or_else(|| c.name.clone());
    Some((stack, block))
}

/// What is said after stopping a container a doze stack owns. Its stack sees the exit as a crash: a container
/// with a published port is started again at the next connection to it, one without is left stopped and marked
/// failed. `doze sleep` puts it to sleep the stack's way.
#[must_use]
pub fn stack_stop(c: &ContainerView) -> Option<Vec<Line>> {
    let (stack, block) = stack_of(c)?;
    let again = if c.request.ports.is_empty() {
        "doze marks it failed until it is woken again"
    } else {
        "doze starts it again at the next connection to it"
    };
    Some(vec![
        Line::of(format!("{} belongs to the stack {stack}: {again}", c.name)),
        Line::of("to put it to sleep the stack's way: ")
            .cool(format!("doze sleep {block}"))
            .dim(format!("   (in {stack})")),
    ])
}

/// What is said after removing a container a doze stack owns: the stack makes it again at its next `doze up`, and
/// until then it cannot wake.
#[must_use]
pub fn stack_rm(c: &ContainerView) -> Option<Vec<Line>> {
    let (stack, _) = stack_of(c)?;
    Some(vec![
        Line::of(format!(
            "{} belongs to the stack {stack}: it cannot wake until the stack makes it again",
            c.name
        )),
        Line::of("make it again: ").cool("doze up").dim(format!(
            "   or take the stack down: doze down   (in {stack})"
        )),
    ])
}

/// `sleep NAME` refused: [`crate::page::sleep_refused`]'s words after its name (the app's), and what to do instead.
/// `None` when it can be put to sleep, or is asleep already (said, not refused).
#[must_use]
pub fn sleep_refusal(c: &ContainerView, fronted: bool, inv: &Invocation) -> Option<Problem> {
    if c.phase == ContainerPhase::Asleep {
        return None;
    }
    let why = crate::page::sleep_refused(c, fronted)?;
    let name = &c.name;
    let p = Problem::new(codes::ENGINE_REFUSED, format!("{name} {why}"));
    Some(match (&c.phase, &c.stack) {
        (ContainerPhase::Exited | ContainerPhase::Created, _) => {
            p.fix(inv.cmd(&format!("start {name}")))
        }
        (ContainerPhase::Waking, _) => p
            .note("it can be put to sleep once it is awake")
            .fix(inv.cmd(&format!("sleep {name}"))),
        (_, Some(stack)) => {
            let (stack, block) = stack_of(c).unwrap_or_else(|| (stack.clone(), name.clone()));
            p.note(format!(
                "the stack {stack} would not know of a sleep asked behind its back"
            ))
            .fix(format!("doze sleep {block}   (in {stack})"))
        }
        _ => p.fix(inv.cmd(&format!("stop {name}"))),
    })
}

/// `sleep` with a container given the engine's `--force`.
#[must_use]
pub fn sleep_force_named(inv: &Invocation) -> Problem {
    Problem::new(
        codes::USAGE,
        "--force is the engine's: `sleep` with a container takes no --force",
    )
    .fix(inv.cmd("sleep --force"))
}

/// `start`, `stop` or `logs` with no container: the engine's verbs that used to be (`engine start`, …), named.
/// `rest` is what else was typed (` --force`, ` -f`).
#[must_use]
pub fn engine_verb(verb: &str, rest: &str, inv: &Invocation) -> Problem {
    let what = match verb {
        "logs" => "prints a container's output",
        "start" => "starts containers",
        _ => "stops containers",
    };
    Problem::new(
        codes::USAGE,
        format!("`{verb}` {what}: name one, or use `engine {verb}` for the engine itself"),
    )
    .note(format!("the containers: {}", inv.cmd("ps -a")))
    .fix(inv.cmd(&format!("engine {verb}{rest}")))
}

/// A container verb given a flag that was the engine's (`stop --force web`).
#[must_use]
pub fn engine_flag(verb: &str, flag: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::USAGE,
        format!("{flag} is the engine's: `{verb}` with a container takes no {flag}"),
    )
    .fix(inv.cmd(&format!("engine {verb} {flag}")))
}

/// No container by that name: the engine's sentence, and where to look.
#[must_use]
pub fn no_such(engine_said: &str, inv: &Invocation) -> Problem {
    Problem::new(codes::ENGINE_NO_SUCH, engine_said).fix(inv.cmd("ps -a"))
}

/// `rm` of one that runs, without `-f`.
#[must_use]
pub fn rm_running(engine_said: &str, name: &str, inv: &Invocation) -> Problem {
    Problem::new(codes::ENGINE_REFUSED, engine_said).fix(inv.cmd(&format!("rm -f {name}")))
}

/// The byte stream the engine gave (a container's output, a command's terminal) could not be opened.
#[must_use]
pub fn stream_failed(why: &str) -> Problem {
    Problem::new(
        codes::ENGINE_MACHINE,
        format!("the engine's stream could not be opened: {why}"),
    )
}

/// After `run -d`: what to type next, as a `Next:` line.
#[must_use]
pub fn ran_detached(c: &ContainerView, inv: &Invocation) -> Line {
    Line::of("Next: ")
        .cool(inv.cmd(&format!("logs -f {}", c.name)))
        .dim(format!("   ·   {}", inv.cmd(&format!("stop {}", c.name))))
}

/// `Unable to find nginx here; pulling it`: said before a `run` pulls what it was not given.
#[must_use]
pub fn pulling_first(image: &str) -> Line {
    Line::new().dim(format!("{image} is not here yet; pulling it"))
}

/// The one quiet line for people who have Docker's CLI: it works with this engine too.
#[must_use]
pub fn docker_too(inv: &Invocation) -> Line {
    Line::new()
        .dim("Docker's CLI works too: ")
        .cool(format!("eval \"$({})\"", inv.cmd("shell-init")))
}

#[cfg(test)]
#[path = "verbs_tests.rs"]
mod tests;
