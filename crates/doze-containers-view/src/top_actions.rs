//! What a person does to a container or the engine from the live view (storyboard tui-12 to tui-14): stopping
//! and removing a container, with the question before a removal; the line under a failed engine; sleeping the
//! engine; the engine's own log; and the sheet of keys.

use super::Key;
use crate::container;
use crate::engine::them;
use crate::format::{bytes, count};
use crate::invocation::Invocation;
use crate::text::{Line, middle};
use crate::verbs::stack_of;
use doze_containers_proto::control::{
    ContainerPhase, ContainerView, EngineView, VmPhase, VolumeView,
};
use doze_display::Tone;

/// What the state column says of a container that was asked to stop, until the engine says it has.
pub const STOPPING: &str = "stopping…";

/// Whether `x` can stop `c`: it runs, or sleeps (a sleeper is stopped without being woken).
#[must_use]
pub fn can_stop(c: &ContainerView) -> bool {
    !matches!(c.phase, ContainerPhase::Created | ContainerPhase::Exited)
}

/// What `x` does to `c`: a doze stack's container is turned off (its stack does it), another is stopped.
#[must_use]
pub fn stop_word(c: &ContainerView) -> &'static str {
    if stack_of(c).is_some() {
        "turn off"
    } else {
        "stop"
    }
}

/// A container that is not stopped is not removed from here: said at once, with the key that stops it. A stack's
/// container stays asleep when turned off, so it is told how it is removed.
#[must_use]
pub fn stop_first(c: &ContainerView) -> String {
    if let Some((stack, _)) = stack_of(c) {
        return format!(
            "{} is the stack {stack}'s: x turns it off, which keeps it gone",
            c.name
        );
    }
    format!(
        "{} is {}: stop it first (x)",
        c.name,
        container::state_word(c.phase)
    )
}

/// The unnamed volumes that only `c` mounts, with what they hold: what `v` would remove with it. The engine says
/// who mounts a volume by id (a fixture by name): either is `c`.
#[must_use]
pub fn own_volumes(c: &ContainerView, volumes: &[VolumeView]) -> (usize, u64) {
    let own: Vec<&VolumeView> = volumes
        .iter()
        .filter(|v| {
            v.anonymous && matches!(v.used_by.as_slice(), [one] if *one == c.id || *one == c.name)
        })
        .collect();
    (own.len(), own.iter().map(|v| v.bytes).sum())
}

/// The question before a container is removed, `Remove happy_kare? It has an unnamed volume (12 MB).`, and under
/// it its keys. A Compose service says that compose brings it back.
#[must_use]
pub fn remove_question(c: &ContainerView, volumes: &[VolumeView]) -> (Line, Line) {
    let (n, held) = own_volumes(c, volumes);
    let mut said = format!(" Remove {}?", c.name);
    match n {
        0 => {}
        1 => said.push_str(&format!(" It has an unnamed volume ({}).", bytes(held))),
        n => said.push_str(&format!(" It has {n} unnamed volumes ({}).", bytes(held))),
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

/// The containers that exited, by name in the order given: what `x clear` removes, all of them after one question.
#[must_use]
pub fn exited(containers: &[ContainerView]) -> Vec<String> {
    containers
        .iter()
        .filter(|c| c.phase == ContainerPhase::Exited)
        .map(|c| c.name.clone())
        .collect()
}

/// How many names the question before a clear-up lists before it says how many more.
const LISTED: usize = 4;

/// The question before the exited containers are removed, naming them: `Remove 3 stopped containers: build-tmp,
/// job, old-web? Their volumes are kept.`, and under it its keys.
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
        1 => format!(" Remove 1 stopped container: {listed}? Its volumes are kept."),
        n => format!(" Remove {n} stopped containers: {listed}? Their volumes are kept."),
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

fn row(keys: &[(&str, &str)]) -> Line {
    let mut l = Line::of("  ");
    let last = keys.len().saturating_sub(1);
    for (n, (key, does)) in keys.iter().enumerate() {
        l = l.bright(format!("{key:<9}")).text(if n == last {
            (*does).to_owned()
        } else {
            format!("{does:<20}")
        });
    }
    l
}

/// Every key of the live view, three to a row.
const KEYS: [&[(&str, &str)]; 12] = [
    &[("↑ ↓ j k", "move"), ("/", "filter"), (":", "go to a view")],
    &[("⏎", "open, wake, start"), ("esc", "back"), ("?", "this")],
    &[
        ("^k", super::search::DOES),
        ("q", "back, or quit"),
        ("g G", "first, last"),
    ],
    &[("l", "logs"), ("s", "shell"), ("d", "details")],
    &[("x", "stop"), ("X", "clear stopped"), ("⌫", "remove")],
    &[
        ("c", "copy address"),
        ("C", "copy connect line"),
        ("[ ]", "other containers"),
    ],
    &[
        ("e", "environment"),
        ("i", "inspect"),
        ("v", "show secrets"),
    ],
    &[
        ("f", "files"),
        ("⏎ ⌫", "in files: open, up"),
        ("s", "in files: save a copy"),
    ],
    &[
        ("⏎", "on a group: open"),
        ("f l", "in it: file, logs"),
        ("a z x", "in it: start, sleep, stop all"),
    ],
    &[
        ("w", "wake the engine"),
        ("Z", "sleep the engine (asks while containers run)"),
    ],
    &[
        ("1…8", "sort by column"),
        ("L", "the engine's log"),
        ("c v", "on disk: clean, volumes"),
    ],
    &[
        ("R", "restart"),
        ("z", "sleep one"),
        ("n N", "match in a log"),
    ],
];

/// The sheet of keys (`?`): every key of the live view, the same in every view, in a window `width` wide.
#[must_use]
pub fn keys_sheet(inv: &Invocation, width: usize) -> Vec<Line> {
    let mut out = vec![Line::of(" Keys").dim("     the same in every view")];
    if width >= 84 {
        out.extend(KEYS.iter().map(|k| row(k)));
    } else {
        let each = if width >= 58 { 2 } else { 1 };
        // The one long phrase is what would be cut in a narrow window.
        let short = |&(key, does): &(&'static str, &'static str)| {
            (key, does.split(" (").next().unwrap_or(does))
        };
        let keys: Vec<(&str, &str)> = KEYS.concat().iter().map(short).collect();
        out.extend(keys.chunks(each).map(row));
    }
    out.push(Line::new());
    out.push(Line::new().dim(format!(
        " Looking wakes nothing. In a pipe: {}",
        inv.cmd("status -w")
    )));
    out
}

/// The keys under the sheet.
#[must_use]
pub fn sheet_legend() -> Vec<Key> {
    vec![Key {
        key: "esc",
        does: "back".to_owned(),
    }]
}

/// The tone of a row that was asked to stop: on its way.
pub const STOPPING_TONE: Tone = Tone::Cool;
