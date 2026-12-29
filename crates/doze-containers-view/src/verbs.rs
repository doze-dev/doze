//! The containers' own verbs (`run`, `start`, `stop`, `restart`, `rm`, `pull`, `exec`): what each did (removing a
//! container a doze stack owns is said by [`crate::stack_remove`]; its stop and start are its stack's:
//! [`crate::stack`]), and the refusal of a verb typed the way the engine's used to be (`stop` with no container was
//! the engine's; it is `engine stop` now).

use crate::Container;
use crate::Here;
use crate::format::seconds;
use crate::invocation::Invocation;
use crate::problem::{Problem, codes};
use crate::text::Line;
use doze_containers_proto::control::ContainerPhase;
use doze_containers_proto::control::Owner;
use doze_display::Look;

pub use doze_containers_proto::labels::BLOCK as BLOCK_LABEL;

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
    /// `kill NAME`.
    Killed,
    /// `kill -s SIGNAL NAME` with a signal that does not end every program.
    Signalled,
    /// `stop NAME` of a doze stack's: its stack's daemon turned it off (`doze off <block>`).
    TurnedOff,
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
            Did::Killed => "killed",
            Did::Signalled => "was sent the signal",
            Did::TurnedOff => "turned off",
        }
    }

    const fn look(self) -> Look {
        match self {
            Did::Started | Did::Woke | Did::WasRunning | Did::Restarted | Did::Signalled => {
                Look::Awake
            }
            Did::Stopped | Did::WasStopped | Did::Slept | Did::WasAsleep => Look::Asleep,
            Did::Removed | Did::TurnedOff | Did::Killed => Look::Off,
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
pub fn stack_of(c: &Container) -> Option<(String, String)> {
    let Owner::DozeStack { stack, block } = &c.owner else {
        return None;
    };
    Some((
        stack.clone(),
        block.clone().unwrap_or_else(|| c.name.clone()),
    ))
}

/// `sleep NAME` refused: [`crate::page::sleep_refused`]'s words after its name (the app's), and what to do instead.
/// `None` when it can be put to sleep, or is asleep already (said, not refused). A doze stack's container is not
/// refused: its sleep is asked of its stack's daemon ([`crate::stack`]).
#[must_use]
pub fn sleep_refusal(c: &Container, here: Here, inv: &Invocation) -> Option<Problem> {
    if c.phase == ContainerPhase::Asleep {
        return None;
    }
    let why = crate::page::sleep_refused(c, here)?;
    let name = &c.name;
    let p = Problem::new(codes::ENGINE_REFUSED, format!("{name} {why}"));
    Some(match c.phase {
        ContainerPhase::Exited | ContainerPhase::Created => {
            p.fix(inv.cmd(&format!("start {name}")))
        }
        ContainerPhase::Waking => p
            .note("it can be put to sleep once it is awake")
            .fix(inv.cmd(&format!("sleep {name}"))),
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
    if verb == "restart" {
        // The engine has no such verb: it is stopped, and starts when it is needed.
        return Problem::new(
            codes::USAGE,
            "`restart` stops containers and starts them again: name one",
        )
        .fix(format!("{}   (lists them)", inv.cmd("ps -a")));
    }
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
    if verb == "restart" {
        return Problem::new(codes::USAGE, format!("`restart` takes no {flag}"))
            .fix(inv.cmd("restart <container>"));
    }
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

/// Said wherever a line to type removes a container.
pub(crate) const FILES_GO: &str = "files written in a container go with it; its volumes stay";

/// `rm` of one that runs, without `-f`.
#[must_use]
pub fn rm_running(engine_said: &str, name: &str, inv: &Invocation) -> Problem {
    Problem::new(codes::ENGINE_REFUSED, engine_said)
        .note(FILES_GO)
        .fix(inv.cmd(&format!("rm -f {name}")))
}

/// `run -it` or `exec -it` with input that comes from a file or a pipe: a container's terminal has no end of input, so
/// what reads it would wait for ever (Docker refuses it too).
#[must_use]
pub fn no_terminal(verb: &str) -> Problem {
    Problem::new(
        codes::USAGE,
        format!(
            "`{verb} -it` types into the container's terminal, and the input here is not a terminal"
        ),
    )
    .fix(format!(
        "leave out -t: `{verb} -i` passes the input on as it is"
    ))
}

/// `kill NAME` refused before it is asked for (`ends`: no program goes on after the signal): there is no process, or a
/// doze stack's daemon runs the container and would take its end for a crash.
#[must_use]
pub fn kill_refusal(c: &Container, ends: bool, inv: &Invocation) -> Option<Problem> {
    let name = &c.name;
    if c.phase == ContainerPhase::Asleep {
        let said = format!("{name} is asleep, so nothing runs in it");
        return Some(
            Problem::new(codes::ENGINE_REFUSED, said)
                .note("a connection wakes it; stop keeps it off")
                .fix(inv.cmd(&format!("stop {name}"))),
        );
    }
    if let Some((stack, _)) = stack_of(c).filter(|_| ends) {
        let said =
            format!("{name} belongs to the stack {stack}, which would take a kill for a crash");
        return Some(
            Problem::new(codes::ENGINE_REFUSED, said).fix(inv.cmd(&format!("stop {name}"))),
        );
    }
    not_running(c, inv)
}

/// Something only a running container does, asked of one that is stopped (or was made and never started). `None`: it is
/// not stopped, so that is not why.
#[must_use]
pub fn not_running(c: &Container, inv: &Invocation) -> Option<Problem> {
    let name = &c.name;
    if crate::restarting::is(c) {
        let said = format!("{name} keeps ending and is between two tries, so nothing runs in it");
        return Some(
            Problem::new(codes::ENGINE_REFUSED, said).fix(inv.cmd(&format!("logs {name}"))),
        );
    }
    let is = match c.phase {
        ContainerPhase::Exited => "is stopped",
        ContainerPhase::Created => "was made and has not been started",
        _ => return None,
    };
    let said = format!("{name} {is}, so nothing runs in it");
    Some(Problem::new(codes::ENGINE_REFUSED, said).fix(inv.cmd(&format!("start {name}"))))
}

/// The refusal of a command in the container `name`, which is paused: Docker's client is what resumes it.
#[must_use]
pub fn paused(name: &str, inv: &Invocation) -> Problem {
    let said = format!("{name} is paused, so no command runs in it");
    let resumes = crate::elsewhere::by_client(&format!("unpause {name}"), inv);
    Problem::new(codes::ENGINE_REFUSED, said).fix(resumes)
}

/// The byte stream the engine gave (a container's output, a command's terminal) could not be opened.
#[must_use]
pub fn stream_failed(why: &str) -> Problem {
    Problem::new(
        codes::ENGINE_MACHINE,
        format!("the engine's stream could not be opened: {why}"),
    )
}

/// The output of `name` ended before the engine had sent all of it; `why`: what is known of that.
#[must_use]
pub fn output_cut(name: &str, why: &str) -> Problem {
    let said = format!("not all of {name}'s output came: {why}");
    Problem::new(codes::ENGINE_MACHINE, said)
}

/// The engine said that what it carried for `name` broke off, and `why`.
#[must_use]
pub fn broken_off(name: &str, why: &str) -> Problem {
    let said = format!("{name} was cut off: {why}");
    Problem::new(codes::ENGINE_MACHINE, said)
}

/// How a line of the engine's begins that it sends in the program's place when a stream breaks.
pub const ENGINE_SAYS: &str = "doze-containers: ";

/// This run's input did not all reach `name`.
#[must_use]
pub fn input_cut(name: &str, why: &str) -> Problem {
    let said = format!("not all of the input went to {name}: {why}");
    Problem::new(codes::ENGINE_MACHINE, said)
}

/// A log in which the engine says that some is missing.
#[must_use]
pub fn output_missing(name: &str) -> Problem {
    let said = format!("some of {name}'s output is missing from its log, which says where");
    Problem::new(codes::OUTPUT_MISSING, said)
}

/// The engine's sentence where output is missing from a log, which is its line's beginning and a part of it.
pub const MISSING_HERE: (&str, &str) = ("doze: ", " of output are missing here.");

/// `run --name` with a name that `c` has.
#[must_use]
pub fn name_taken(c: &Container, inv: &Invocation) -> Problem {
    let name = &c.name;
    let (is, force) = match crate::container::is_awake(c) || c.phase == ContainerPhase::Asleep {
        true => (crate::container::state(c), "-f "),
        false => ("stopped", ""),
    };
    Problem::new(
        codes::ENGINE_REFUSED,
        format!("there is a container named {name} already, {is}"),
    )
    .note(format!(
        "to take its place, remove it first: {}",
        inv.cmd(&format!("rm {force}{name}"))
    ))
    .note(FILES_GO)
    .fix("run it again with another --name")
}

/// After `run -d`: what to type next, as a `Next:` line.
#[must_use]
pub fn ran_detached(c: &Container, inv: &Invocation) -> Line {
    Line::of("Next: ")
        .cool(inv.cmd(&format!("logs -f {}", c.name)))
        .dim(format!("   ·   {}", inv.cmd(&format!("stop {}", c.name))))
}

/// After Ctrl-C under `run`, when the program goes on.
#[must_use]
pub fn ignores_ctrl_c(name: &str) -> Line {
    Line::of(format!(
        "{name} was told to end (Ctrl-C) and has not yet. Press it again to leave it running"
    ))
}

/// In a session, or under `run`, when the engine did not answer after Ctrl-C.
#[must_use]
pub fn no_answer_leave() -> Line {
    Line::of("the containers engine does not answer. Press Ctrl-C again to leave this session")
}

/// When nothing comes of a command and the engine does not answer for it; `patience`: how long it is waited for.
#[must_use]
pub fn no_answer_waits(patience: std::time::Duration) -> Line {
    Line::of(format!(
        "the containers engine does not answer. Waiting {} s for it; Ctrl-C ends that",
        patience.as_secs()
    ))
}

/// After [`no_answer_leave`], once the engine answers all the same.
#[must_use]
pub fn answers_again() -> Line {
    Line::of("the containers engine answers again")
}

/// A session a person left because the engine did not answer.
#[must_use]
pub fn no_answer_left(name: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_DOWN,
        "the containers engine does not answer, so its session was left",
    )
    .note(format!("what ran in {name} may still run"))
    .fix(inv.cmd("doctor"))
}

/// What was asked of the container `name` got no answer in `waited`, from an engine that does say hello: what hangs is the
/// machine its containers run in.
#[must_use]
pub fn machine_hangs(name: &str, waited: std::time::Duration, inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_MACHINE,
        format!(
            "the engine did not say in {} s that {name} got the signal",
            waited.as_secs()
        ),
    )
    .note("the machine that the containers run in may hang; stopping it ends all of them")
    .fix(inv.cmd("engine stop --force"))
}

/// `stop` of a container that its restart policy starts again and that ends at once each time.
#[must_use]
pub fn ends_too_soon(name: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_REFUSED,
        format!("{name} ends before it can be stopped, and is started again"),
    )
    .note("it is over once it is removed")
    .note(FILES_GO)
    .fix(inv.cmd(&format!("rm -f {name}")))
}

/// `logs --since` with what is no time; `example`: one that is.
#[must_use]
pub fn not_a_time(said: &str, example: &str) -> Problem {
    Problem::new(codes::USAGE, format!("`{said}` is not a time")).note(format!(
        "a time ago (10m, 1h30m), or a date or time ({example})"
    ))
}

/// A command the engine neither ran nor said why.
#[must_use]
pub fn no_reason(name: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_MACHINE,
        format!("the engine did not say how the command in {name} ended"),
    )
    .fix(inv.cmd("doctor"))
}

/// A container under `run` whose end the engine did not say.
#[must_use]
pub fn end_unknown(name: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_MACHINE,
        format!("the engine did not say how {name} ended"),
    )
    .note("what it ran may have failed")
    .fix(inv.cmd("doctor"))
}

/// `web still runs. End it: dzc stop web`: a run that ended before its container did.
#[must_use]
pub fn still_runs(name: &str, inv: &Invocation) -> Line {
    Line::of(format!("{name} still runs. End it: ")).cool(inv.cmd(&format!("stop {name}")))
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
