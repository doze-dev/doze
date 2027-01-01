//! What a person does to a container or the engine from the live view: stopping
//! and removing a container, with the question before a removal; the line under a failed engine; sleeping the
//! engine; and the engine's own log.

use crate::Container;
use crate::container;
use crate::engine::them;
use crate::format::count;
use crate::invocation::Invocation;
use crate::text::{Line, middle};
use crate::verbs::stack_of;
use doze_containers_proto::control::{ContainerPhase, EngineView, VmPhase, VolumeView};
use doze_display::Tone;

/// What the state column says of a container that was asked to stop, until the engine says it has.
pub const STOPPING: &str = "stopping…";

/// Whether `x` can stop `c`: it runs, or sleeps (a sleeper is stopped without being woken).
#[must_use]
pub fn can_stop(c: &Container) -> bool {
    !matches!(c.phase, ContainerPhase::Created | ContainerPhase::Exited)
}

/// Whether `x` ends `c`: it can be stopped, or is down only until it is started again.
#[must_use]
pub fn can_end(c: &Container) -> bool {
    can_stop(c) || crate::restarting::is(c)
}

/// Said when the engine found nothing to stop in `c`, which it is about to start again all the same.
#[must_use]
pub fn ends_too_soon(c: &Container, inv: &Invocation) -> String {
    let p = crate::verbs::ends_too_soon(&c.name, inv);
    format!("{}: ⌫ removes it", p.message)
}

/// What `x` does to `c`: a doze stack's container is turned off (its stack does it), another is stopped.
#[must_use]
pub fn stop_word(c: &Container) -> &'static str {
    if stack_of(c).is_some() {
        "turn off"
    } else {
        "stop"
    }
}

/// A container that is not stopped is not removed from here: said at once, with the key that stops it. A stack's
/// container stays asleep when turned off, so it is told how it is removed.
#[must_use]
pub fn stop_first(c: &Container) -> String {
    if let Some((stack, _)) = stack_of(c) {
        return format!(
            "{} is the stack {stack}'s: x turns it off, which keeps it gone",
            c.name
        );
    }
    format!("{} is {}: stop it first (x)", c.name, container::state(c))
}

/// The unnamed volumes that only `c` mounts: what `v` would remove with it. The engine says who mounts a volume by id
/// (a fixture by name): either is `c`.
#[must_use]
pub fn own_volumes<'a>(c: &Container, volumes: &'a [VolumeView]) -> Vec<&'a VolumeView> {
    volumes
        .iter()
        .filter(|v| {
            v.anonymous && matches!(v.used_by.as_slice(), [one] if *one == c.id || *one == c.name)
        })
        .collect()
}

/// The question before a container is removed, `Remove happy_kare? It has an unnamed volume (12 MB).`, and under
/// it its keys. A Compose service says that compose brings it back.
#[must_use]
pub fn remove_question(c: &Container, volumes: &[VolumeView]) -> (Line, Line) {
    let own = own_volumes(c, volumes);
    let (n, held) = (own.len(), crate::volumes::held(own.iter().map(|v| v.bytes)));
    let mut said = format!(" Remove {}?", c.name);
    match n {
        0 => {}
        1 => said.push_str(&format!(" It has an unnamed volume ({held}).")),
        n => said.push_str(&format!(" It has {n} unnamed volumes ({held}).")),
    }
    if matches!(
        c.owner,
        doze_containers_proto::control::Owner::Compose { .. }
    ) {
        said.push_str(" Compose will bring it back on its next up.");
    }
    let l = Line::of("   ").bright("y");
    let keys = if n == 0 {
        l.text(" remove    ").bright("n").text(" no")
    } else {
        l.text(if n == 1 {
            " remove, keep the volume    "
        } else {
            " remove, keep the volumes    "
        })
        .bright("v")
        .text(if n == 1 {
            " remove with its volume    "
        } else {
            " remove with its volumes    "
        })
        .bright("n")
        .text(" no")
    };
    (Line::of(said), keys)
}

/// Whether `X` clears `c` away: it exited, and is not about to be started again.
#[must_use]
pub fn can_clear(c: &Container) -> bool {
    c.phase == ContainerPhase::Exited && !crate::restarting::is(c)
}

/// The containers that `X` removes, by name in the order given, all of them after one question.
#[must_use]
pub fn exited(containers: &[Container]) -> Vec<String> {
    containers
        .iter()
        .filter(|c| can_clear(c))
        .map(|c| c.name.clone())
        .collect()
}

/// How many names the question before a clear-up lists before it says how many more.
const LISTED: usize = 4;

/// The question before the exited containers are removed, naming them: `Remove 3 stopped containers: build-tmp,
/// job, old-web? Their volumes are kept, other files go.`, and under it its keys.
#[must_use]
pub fn clear_question(names: &[String]) -> (Line, Line) {
    let mut listed = names
        .iter()
        .take(LISTED)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if names.len() > LISTED {
        listed.push_str(&format!(" and {} more", names.len() - LISTED));
    }
    let said = match names.len() {
        1 => {
            format!(" Remove 1 stopped container: {listed}? Its volumes are kept, other files go.")
        }
        n => format!(
            " Remove {n} stopped containers: {listed}? Their volumes are kept, other files go."
        ),
    };
    let keys = Line::of("   ")
        .bright("y")
        .text(" remove them    ")
        .bright("n")
        .text(" no");
    (Line::of(said), keys)
}

/// The line under the header of an engine that could not wake: the rest of its problem, or what to do about it.
/// The step and the first line of the reason are in the header itself ([`crate::engine::line`]).
#[must_use]
pub fn trouble(v: &EngineView) -> Line {
    let Some(p) = v.problem.as_ref().filter(|_| v.vm == VmPhase::Failed) else {
        return Line::new();
    };
    match p.message.lines().nth(1).or(p.hint.as_deref()) {
        Some(more) => Line::new().dim(format!(" {more}")),
        None => Line::new(),
    }
}

/// The question before the engine is put to sleep while containers are awake: who they are and what happens to
/// them, and under it the two keys.
#[must_use]
pub fn sleep_question(awake: &[String]) -> (Line, Line) {
    // Three fit on a line with their names cut; of more, two are named and the rest counted.
    let shown = if awake.len() > 3 { 2 } else { awake.len() };
    let mut said = awake
        .iter()
        .take(shown)
        .map(|n| middle(n, 22))
        .collect::<Vec<_>>()
        .join(", ");
    if awake.len() > shown {
        said.push_str(&format!(" and {} more", awake.len() - shown));
    }
    let are = count(awake.len(), "container is", "containers are");
    (
        Line::of(format!(" {are} awake: {said}.")),
        Line::of(format!(
            " Sleeping the engine stops {}. Sleep anyway?   ",
            them(awake.len())
        ))
        .bright("y")
        .text(" sleep    ")
        .bright("n")
        .text(" no"),
    )
}

/// Said when a key was meant for the container `gone`, in whose place `now` is selected.
#[must_use]
pub fn has_gone(gone: &str, now: &str) -> String {
    format!("{gone} is gone, nothing was done: {now} is selected now")
}

/// Said when a key was meant for the container `hidden`, which the filter no longer shows, and `now` is selected.
#[must_use]
pub fn is_hidden(hidden: &str, now: &str) -> String {
    format!("{hidden} no longer matches the filter, nothing was done: {now} is selected now")
}

/// Said when a key was meant for the container `back`, which went and is there again, and `now` was selected meanwhile.
#[must_use]
pub fn is_back(back: &str, now: &str) -> String {
    format!("{back} went and came back, nothing was done: {now} is selected now")
}

/// What becomes of a restart that is left between its two halves.
#[must_use]
pub fn half_restarted(name: &str) -> String {
    format!("{name} is being restarted, and would stay stopped")
}

/// What becomes of a group's start that is left before its last member.
#[must_use]
pub fn half_started(group: &str) -> String {
    format!("{group} is being started, and the rest of it would not be")
}

/// What becomes of a file's copy that is left before its end.
#[must_use]
pub fn half_saved(file: &str) -> String {
    format!("{file} is being saved, and would not be whole")
}

/// Asked when the person leaves while `under_way` is: what it is, and the keys.
#[must_use]
pub fn leave_question(under_way: &[&str]) -> Vec<Line> {
    let mut said: Vec<Line> = under_way
        .iter()
        .map(|s| Line::of(format!(" {s}.")))
        .collect();
    let keys = Line::of("   ").bright("q");
    let keys = keys.text(" leave now    ").bright("esc").text(" stay    ");
    said.push(keys.text("or wait: it closes when this is done"));
    said
}

/// The first line of the engine's own log: where the person is, and the engine's state at the right.
#[must_use]
pub fn engine_log_steps() -> [&'static str; 2] {
    ["engine", "log"]
}

/// What the engine's log says when its file cannot be read.
#[must_use]
pub fn no_engine_log(path: &str, why: &str) -> String {
    format!("the engine's log could not be read ({path}): {why}")
}

/// The tone of a row that was asked to stop: on its way.
pub const STOPPING_TONE: Tone = Tone::Cool;
