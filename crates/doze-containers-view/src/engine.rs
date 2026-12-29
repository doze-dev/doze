//! The engine as every surface says it: its state with the mark, the engine line, `status`'s lines, what a verb
//! did, and the question before a verb that would stop containers.

use crate::Container;
use crate::disk;
use crate::docker::Docker;
use crate::format::{bytes, count, seconds, span};
use crate::invocation::{Invocation, Os};
use crate::problem::{Problem, codes};
use crate::text::Line;
use crate::{needs, wake};
use doze_containers_proto::control::{DiskView, EngineView, VmPhase};
use doze_display::{Look, Tone};

/// The VM's state in Doze's words: what `state` says in a document.
#[must_use]
pub fn state_word(p: VmPhase) -> &'static str {
    match p {
        VmPhase::Asleep => Look::Asleep.word(),
        VmPhase::Waking => Look::Waking.word(),
        VmPhase::Awake => Look::Awake.word(),
        VmPhase::Stopping => "stopping",
        VmPhase::Failed => Look::Failed.word(),
    }
}

/// The glyph and tone of the VM's state.
#[must_use]
pub fn glyph(p: VmPhase) -> (&'static str, Tone) {
    let look = match p {
        VmPhase::Asleep => Look::Asleep,
        VmPhase::Waking | VmPhase::Stopping => Look::Waking,
        VmPhase::Awake => Look::Awake,
        VmPhase::Failed => Look::Failed,
    };
    (look.glyph(), look.tone())
}

/// `● awake`, `· asleep`: the glyph and the word, in the state's tone.
#[must_use]
pub fn state(p: VmPhase) -> Line {
    let (g, tone) = glyph(p);
    Line::new().span(tone, format!("{g} {}", state_word(p)))
}

/// The step a wake failed at: the engine's own word for it while its view keeps one, otherwise the step the
/// standing `wake-failed` notice was made from (the engine drops `step` from a failed view and keeps it in the
/// notice's facts). Every surface that says "failed at boot" reads it here.
#[must_use]
pub fn failed_step(v: &EngineView) -> Option<&str> {
    if v.vm != VmPhase::Failed {
        return None;
    }
    let noticed = || {
        v.needs_you
            .iter()
            .rev()
            .filter(|n| !n.cleared && needs::Kind::of(&n.kind) == needs::Kind::WakeFailed)
            .find_map(|n| n.details.get("step"))
            .map(String::as_str)
    };
    v.step
        .as_deref()
        .or_else(noticed)
        .filter(|step| !step.is_empty())
}

/// The engine line: `● awake 41m · VM 1.1 GB (warm 140 MB) · 4 running · sleeps in 3m`,
/// `· asleep 3h12m · 7.9 MB · 0 running`, `◌ waking 0s (boot)`, `✗ failed at boot · why`.
#[must_use]
pub fn line(v: &EngineView, now_ms: u64) -> Line {
    let mut l = state(v.vm);
    if v.vm == VmPhase::Failed {
        if let Some(step) = failed_step(v) {
            l = l.text(format!(" at {step}"));
        }
        if let Some(first) = v.problem.as_ref().and_then(|p| p.message.lines().next()) {
            l = l.text(format!(" · {first}"));
        }
        return l;
    }
    if let Some(since) = v.since_ms {
        l = l.text(format!(" {}", span(now_ms.saturating_sub(since))));
    }
    if v.vm == VmPhase::Waking {
        return match &v.step {
            Some(step) => l.dim(format!(" ({step})")),
            None => l,
        };
    }
    let mut parts = Vec::new();
    if v.vm == VmPhase::Awake && v.footprint_bytes > 0 {
        parts.push(match v.warm_bytes {
            Some(w) => format!("VM {} (warm {})", bytes(v.footprint_bytes), bytes(w)),
            None => format!("VM {}", bytes(v.footprint_bytes)),
        });
    }
    if let (VmPhase::Asleep, Some(b)) = (v.vm, v.daemon_bytes) {
        parts.push(bytes(b));
    }
    parts.push(format!("{} running", v.running));
    if let Some(at) = v.sleeps_at_ms {
        parts.push(format!("sleeps in {}", span(at.saturating_sub(now_ms))));
    }
    l.text(format!(" · {}", parts.join(" · ")))
}

/// What `status` is said about.
#[derive(Debug, Clone, Copy)]
pub struct Status<'a> {
    /// The engine.
    pub view: &'a EngineView,
    /// Now, in milliseconds since the epoch.
    pub now_ms: u64,
    /// What it holds on disk, when that was asked.
    pub disk: Option<&'a DiskView>,
    /// Docker's side, when it was looked at.
    pub docker: Option<&'a Docker>,
    /// The last wake, as [`wake::latest`] gives it: the same one, with the same figure, the list says.
    pub last: Option<wake::Shown<'a>>,
    /// The containers, to name the one a wake was for.
    pub containers: &'a [Container],
    /// The system.
    pub os: Os,
    /// How the program was typed.
    pub inv: &'a Invocation,
}

/// What needs the person, each notice under its key `notice`: what it is, then the way on.
fn notices(s: &Status<'_>) -> Vec<(&'static str, Line)> {
    let mut out = Vec::new();
    for i in needs::beside_the_state(s.view, s.containers) {
        out.push(("notice", Line::of(i.title.replace('\n', " "))));
        if !i.detail.is_empty() {
            out.push(("", Line::new().dim(i.detail.replace('\n', " "))));
        }
        out.extend(i.way_on(s.inv).map(|l| ("", l)));
    }
    out
}

/// `status`'s lines, each under its key (`engine`, `notice`, `wakes`, `last`, `disk`, `docker`, `version`; a failed engine
/// says `engine`, `fix` and `log`). A line with an empty key continues the one above.
#[must_use]
pub fn status(s: &Status<'_>) -> Vec<(&'static str, Line)> {
    let v = s.view;
    let mut out = vec![("engine", line(v, s.now_ms))];
    if v.vm == VmPhase::Failed {
        if let Some(p) = &v.problem {
            out.extend(p.message.lines().skip(1).map(|l| ("", Line::new().dim(l))));
            if let Some(hint) = &p.hint {
                out.push(("fix", Line::of(hint.clone())));
            }
        }
        out.extend(notices(s));
        out.push(("log", Line::new().cool(s.inv.cmd("engine logs -n 40"))));
        return out;
    }
    out.extend(notices(s));
    out.push((
        "wakes",
        Line::of(match v.wakes_in_ms {
            Some(ms) => format!("usually {} on {}", seconds(ms), s.os.this_machine()),
            None => "no wake measured yet".to_owned(),
        }),
    ));
    if let Some(shown) = &s.last {
        out.push(("last", wake::line(shown, s.containers, s.inv, true)));
    }
    if let Some(d) = s.disk {
        out.push(("disk", Line::of(disk::summary(d))));
    }
    if let Some(d) = s.docker {
        out.push(("docker", Line::of(d.status_line())));
    }
    out.push(("version", Line::of(v.version.clone())));
    out
}

/// What is said under `status`: how to get a docker when there is none.
#[must_use]
pub fn status_next(docker: Option<&Docker>) -> Option<Line> {
    let install = docker?.install_cli.as_ref()?;
    Some(
        Line::of("Next: ")
            .cool(install.clone())
            .text("        (there is no docker on your PATH)"),
    )
}

/// The verbs that stop the VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopVerb {
    /// `sleep`: the VM stops, the daemon stays.
    Sleep,
    /// `stop`: the VM, then the daemon.
    Stop,
}

impl StopVerb {
    /// The word typed.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            StopVerb::Sleep => "sleep",
            StopVerb::Stop => "stop",
        }
    }

    /// As it is typed after the program: `sleep`, `engine stop`.
    #[must_use]
    pub const fn typed(self) -> &'static str {
        match self {
            StopVerb::Sleep => "sleep",
            StopVerb::Stop => "engine stop",
        }
    }

    const fn ing(self) -> &'static str {
        match self {
            StopVerb::Sleep => "sleeping",
            StopVerb::Stop => "stopping",
        }
    }
}

/// What a verb did, said above the engine line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Did {
    /// `wake` when it was awake already.
    WasAwake,
    /// `wake`.
    Woke,
    /// `stop` or `sleep` when it was asleep already.
    WasAsleep,
    /// `stop`.
    Stopped,
    /// `sleep`.
    Slept,
}

impl Did {
    /// The words after "the engine", and in a document's `did`.
    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            Did::WasAwake => "was already awake",
            Did::Woke => "woke",
            Did::WasAsleep => "was already asleep",
            Did::Stopped => "stopped (it starts again when a container needs it)",
            Did::Slept => "is asleep",
        }
    }
}

/// `● the engine woke in 0.4 s · stopped shop-web-1, shop-worker-1`.
#[must_use]
pub fn did_line(v: &EngineView, did: Did, took_ms: Option<u64>, stopped: &[String]) -> Line {
    let (g, tone) = glyph(v.vm);
    let mut text = format!(" the engine {}", did.words());
    if let Some(ms) = took_ms {
        text.push_str(&format!(" in {}", seconds(ms)));
    }
    if !stopped.is_empty() {
        text.push_str(&format!(" · stopped {}", stopped.join(", ")));
    }
    Line::new().span(tone, g).text(text)
}

/// What is said on stderr while a wake is worth waiting for.
#[must_use]
pub fn waking_notice(usually_ms: Option<u64>, os: Os) -> String {
    match usually_ms {
        Some(ms) => format!(
            "◌ Waking containers (usually {} on {})…",
            seconds(ms),
            os.this_machine()
        ),
        None => "◌ Waking containers…".to_owned(),
    }
}

/// What is said on stderr while something that is quick takes long; `to`: `to start web`.
#[must_use]
pub fn late_notice(to: &str) -> String {
    format!("◌ Waiting for the containers engine {to}…")
}

/// `word` with its first letter a capital.
fn capital(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
        None => String::new(),
    }
}

pub(crate) fn them(n: usize) -> &'static str {
    if n == 1 { "it" } else { "them" }
}

/// Before `sleep` or `stop` while containers are awake: the two lines said, and the question.
#[must_use]
pub fn stop_ask(verb: StopVerb, awake: &[String]) -> (Vec<Line>, String) {
    let lines = vec![
        Line::of(format!(
            "{} awake: {}",
            count(awake.len(), "container is", "containers are"),
            awake.join(", ")
        )),
        Line::of(format!(
            "{} the engine stops {}. Volumes and images stay.",
            capital(verb.ing()),
            them(awake.len())
        )),
    ];
    (lines, format!("{} anyway?", capital(verb.word())))
}

/// The same refusal with no one to ask: exit 9, naming the flag.
#[must_use]
pub fn containers_awake(verb: StopVerb, awake: usize, inv: &Invocation) -> Problem {
    Problem::new(
        codes::CONTAINERS_RUNNING,
        format!(
            "{} awake; {} the engine would stop {}",
            count(awake, "container is", "containers are"),
            verb.ing(),
            them(awake)
        ),
    )
    .fix(inv.cmd(&format!("{} --force", verb.typed())))
}

/// The engine's own refusal of a stop (containers started meanwhile).
#[must_use]
pub fn stop_refused(verb: StopVerb, message: &str, inv: &Invocation) -> Problem {
    Problem::new(codes::CONTAINERS_RUNNING, message)
        .fix(inv.cmd(&format!("{} --force", verb.typed())))
}

/// The engine went away under a watch.
#[must_use]
pub fn went_away(why: &str, inv: &Invocation) -> Problem {
    Problem::new(codes::ENGINE_DOWN, format!("the engine went away: {why}")).fix(format!(
        "{}   (connecting starts an activated engine again)",
        inv.cmd("status -w")
    ))
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
