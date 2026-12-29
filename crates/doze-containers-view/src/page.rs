//! One container's page, in the shape of a service's page: the head, then Reach it, the
//! state card, Vitals, and the Shell tab's two commands. Everything is from the engine's container view, its
//! volumes and its images; nothing is offered that the engine has no operation for (no Pin awake). Sleep now is
//! `container.sleep`, offered only where something wakes it again.

use crate::Container;
use crate::Here;
use crate::address;
use crate::container::{self, Memory};
use crate::format::{ago, bytes, count, held, seconds, span};
use crate::invocation::{Invocation, Os};
use crate::list;
use crate::text::Mark;
use crate::wake;
use doze_containers_proto::control::{
    ContainerPhase, EngineView, ImageView, Owner, Sleep, VolumeView,
};
use doze_runspec::{Mount, NetworkMode, RestartPolicy};

pub use doze_containers_proto::labels::COMPOSE_SERVICE;

/// What a person can do to a container from its page: an engine operation, or a stack's verb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// `container.start` on a sleeping container.
    Wake,
    /// `container.start` on a stopped one.
    Start,
    /// `container.sleep` on an awake one that a connection wakes again ([`can_sleep`]).
    Sleep,
    /// `container.stop`.
    Stop,
    /// `container.remove`, after asking.
    Remove,
    /// A doze stack's container, in Stop's place: its stack's daemon turns it off (`doze off <block>`).
    TurnOff,
    /// A doze stack's container, in Start's place: its stack's daemon turns it on (`doze on <block>`).
    TurnOn,
}

impl Verb {
    /// The word on its button; one that asks first ends in `…`.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Verb::Wake => "Wake",
            Verb::Start => "Start",
            Verb::Sleep => "Sleep now",
            Verb::Stop => "Stop",
            Verb::Remove => "Remove…",
            Verb::TurnOff => "Turn off",
            Verb::TurnOn => "Turn on",
        }
    }
}

/// One fact of a card: its key, its value, and a quiet note after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    /// `Address`.
    pub k: &'static str,
    /// `localhost:5432`.
    pub v: String,
    /// `held while asleep`.
    pub note: String,
    /// Whether the value is something to copy (an address, a name).
    pub mono: bool,
    /// What Copy puts on the clipboard when it is not the value: a web address with its scheme
    /// (`http://web.containers.doze`). Empty: the value.
    pub copy: String,
}

fn fact(k: &'static str, v: impl Into<String>, note: impl Into<String>, mono: bool) -> Fact {
    Fact {
        k,
        v: v.into(),
        note: note.into(),
        mono,
        copy: String::new(),
    }
}

/// A command a person can copy, with what running it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// What it does: `Opens a shell in it.`
    pub says: String,
    /// `doze containers exec -it blog-db-1 sh`.
    pub line: String,
}

/// One container's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// Its name.
    pub name: String,
    /// The mark and state word of its pill.
    pub mark: Mark,
    /// `asleep`, `awake`, `exited (1)`.
    pub state: String,
    /// `postgres:17 · compose project blog, service db · created 2 days ago`.
    pub sub: String,
    /// The head's buttons.
    pub verbs: Vec<Verb>,
    /// Reach it: Address, Also at, Published, Connect, From containers, Volume.
    pub reach: Vec<Fact>,
    /// What Open in the browser opens, for a container whose web port the engine found: its name, with its port only
    /// when nothing holds doze's front door. `None`: nothing a browser opens.
    pub open: Option<String>,
    /// The state card's title: `Asleep`, `Awake`, `Stopped`.
    pub card: String,
    /// The state card's sentence.
    pub sentence: String,
    /// The state card's facts: `Sleeps`, `Woken`, `Last woken by`.
    pub sleep: Vec<Fact>,
    /// Vitals: `Memory`, `Image`, `Health`.
    pub vitals: Vec<Fact>,
    /// The commands that open a shell in it from a terminal of the person's own (the app's Shell tab offers the first to copy).
    pub shell: Vec<Command>,
}

/// What the page is said from.
#[derive(Debug, Clone, Copy)]
pub struct About<'a> {
    /// Every container (to name the one a wake was for).
    pub containers: &'a [Container],
    /// The engine, when it answered.
    pub engine: Option<&'a EngineView>,
    /// The volumes, for their sizes.
    pub volumes: &'a [VolumeView],
    /// The images, for the image's size and platform.
    pub images: &'a [ImageView],
    /// Now, in milliseconds since the epoch.
    pub now_ms: u64,
    /// The system.
    pub os: Os,
    /// How far a name gets on this machine.
    pub here: Here,
    /// The front door the commands it offers are typed through (`doze containers` in the app, `dzc` alone).
    pub inv: crate::invocation::Invocation,
    /// Its doze stack turned it off (its daemon says so; the engine keeps it asleep): `crate::stack::turned_off`.
    pub stack_off: bool,
}

/// Why `c` cannot be put to sleep now, said after its name; `None` when it can: it is awake, and something wakes it
/// again (an address: its name or a published port, which the engine keeps open while it sleeps). A doze stack's
/// container can: its sleep is asked of the stack's daemon, as `doze sleep <block>` asks it (`verbs::stack_of`),
/// never of the engine behind the stack's back.
#[must_use]
pub fn sleep_refused(c: &Container, here: Here) -> Option<&'static str> {
    // Whether something wakes it is the engine's matter: a name it holds does, for other containers too, whether or not
    // this machine finds names.
    let here = if here.named() { here } else { Here::Ports };
    match c.phase {
        ContainerPhase::Asleep => Some("is asleep already"),
        ContainerPhase::Exited | ContainerPhase::Created => {
            Some("is stopped, and a stopped container does not sleep")
        }
        ContainerPhase::Waking => Some("is waking"),
        // A stack's is asked of its daemon, which holds its port whether or not it is known here.
        ContainerPhase::Running | ContainerPhase::Dozing => (address::of(c, here).is_none()
            && !address::unsaid(c, here))
        .then_some("has no address, so nothing would wake it again: Stop it instead"),
    }
}

/// Whether `c` can be put to sleep now ([`sleep_refused`] says why not).
#[must_use]
pub fn can_sleep(c: &Container, here: Here) -> bool {
    sleep_refused(c, here).is_none()
}

fn verbs(c: &Container, here: Here) -> Vec<Verb> {
    match c.phase {
        ContainerPhase::Asleep => vec![Verb::Wake, Verb::Stop, Verb::Remove],
        _ if can_sleep(c, here) => vec![Verb::Sleep, Verb::Stop, Verb::Remove],
        ContainerPhase::Running | ContainerPhase::Dozing | ContainerPhase::Waking => {
            vec![Verb::Stop, Verb::Remove]
        }
        ContainerPhase::Created | ContainerPhase::Exited => vec![Verb::Start, Verb::Remove],
    }
}

fn sub(c: &Container, now_ms: u64) -> String {
    let mut parts = vec![c.image.clone()];
    match &c.owner {
        Owner::Compose { project, service } => parts.push(match service {
            Some(service) => format!("compose project {project}, service {service}"),
            None => format!("compose project {project}"),
        }),
        Owner::DozeStack { stack, .. } => parts.push(format!("stack {stack}")),
        Owner::None => {}
    }
    parts.push(format!(
        "created {}",
        ago(now_ms.saturating_sub(c.created_ms))
    ));
    parts.join(" · ")
}

/// How it is reached (`docs/addresses.md`): its address first, then its other ports at the name, its
/// published ports as mappings, and how to connect to what is not a web server.
fn addresses(c: &Container, here: Here) -> Vec<Fact> {
    let Some(a) = address::of(c, here) else {
        return vec![fact(
            "Address",
            "-",
            if address::unsaid(c, here) {
                address::NAMES_OFF
            } else if crate::names::name_of(c).is_some() {
                "not published, and .doze names do not work on this machine"
            } else {
                "no .doze name and no published port: nothing on this machine reaches it"
            },
            false,
        )];
    };
    let mut note: Vec<&str> = a.note.into_iter().collect();
    if c.phase == ContainerPhase::Asleep {
        note.push("held while asleep: a connection wakes it");
    }
    let mut out = vec![Fact {
        copy: a.copy.clone(),
        ..fact("Address", a.shown.clone(), note.join(" · "), true)
    }];
    out.extend(a.more.iter().map(|m| fact("Also at", m.clone(), "", true)));
    out.extend(
        address::published(c)
            .into_iter()
            .map(|p| fact("Published", p, "this Mac's port → the container's", true)),
    );
    if let Some(line) = address::connect(c, &a) {
        out.push(fact("Connect", line, "", true));
    }
    out
}

fn reach(c: &Container, volumes: &[VolumeView], here: Here) -> Vec<Fact> {
    let mut out = [addresses(c, here), crate::listening::facts(c, here)].concat();
    if let NetworkMode::Named(network) = &c.request.network_mode {
        let host = c
            .request
            .labels
            .get(COMPOSE_SERVICE)
            .unwrap_or(&c.name)
            .clone();
        for p in container::ports(c) {
            out.push(fact(
                "From containers",
                format!("{host}:{}", p.container),
                format!("on network {network}"),
                true,
            ));
        }
    }
    for m in &c.request.mounts {
        if let Mount::Volume {
            name: Some(name),
            target,
            ..
        } = m
        {
            // An unnamed volume's name is 64 hex digits nobody typed: it is said as the container's own. A size the
            // engine has not measured (0) is not said as nothing.
            let v = volumes.iter().find(|v| &v.name == name);
            let size = v
                .filter(|v| v.bytes > 0)
                .map_or_else(|| "-".to_owned(), |v| bytes(v.bytes));
            if v.is_some_and(|v| v.anonymous) {
                out.push(fact("Volume", format!("its own → {target}"), size, false));
            } else {
                out.push(fact("Volume", format!("{name} → {target}"), size, true));
            }
        }
    }
    out
}

fn usually(a: &About<'_>) -> String {
    a.engine
        .and_then(|e| e.connect_wakes_in_ms)
        .map(|ms| format!(": usually {} on {}", seconds(ms), a.os.this_machine()))
        .unwrap_or_default()
}

fn sentence(c: &Container, a: &About<'_>) -> String {
    match c.phase {
        ContainerPhase::Asleep => {
            let mut s = match c.slept_at_ms {
                Some(t) => format!("Fell asleep {} ago", span(a.now_ms.saturating_sub(t))),
                None => "Asleep".to_owned(),
            };
            if let Sleep::After(secs) = c.sleep {
                s.push_str(&format!(
                    ", after {} with no connection",
                    span(u64::from(secs) * 1000)
                ));
            }
            s.push('.');
            if address::of(c, a.here).is_some() {
                s.push_str(&format!(" A connection to its address wakes it{}.", usually(a)));
            }
            s
        }
        ContainerPhase::Exited => match c.exit_code {
            Some(_) => format!(
                "{}. {}",
                crate::ending::sentence(c, &Invocation::DOZE).unwrap_or_default(),
                starts_again(c)
                    .unwrap_or_else(|| "Nothing wakes a stopped container.".to_owned())
            ),
            None => "It is stopped. Nothing wakes a stopped container.".to_owned(),
        },
        ContainerPhase::Created => "Made, and never started.".to_owned(),
        ContainerPhase::Waking => "Waking from sleep.".to_owned(),
        ContainerPhase::Dozing => {
            "Frozen in place while idle: it still holds its memory, and a connection thaws it at once."
                .to_owned()
        }
        ContainerPhase::Running if container::is_starting(c) => format!(
            "Starting: {}.",
            list::reason(c, a.engine, a.now_ms).unwrap_or_default()
        ),
        ContainerPhase::Running => {
            let up = c
                .started_ms
                .map(|t| format!("Awake for {}.", span(a.now_ms.saturating_sub(t))))
                .unwrap_or_else(|| "Awake.".to_owned());
            if let Some(again) = starts_again(c).filter(|_| c.failures > 0) {
                return format!("{up} {again}");
            }
            match list::reason_among(c, a.containers, a.engine, a.now_ms) {
                Some(r) => format!("{up} {}.", capital(&r)),
                None => up,
            }
        }
    }
}

/// What its restart rule does when it ends by itself: `It failed 8 times in the last minute and starts again by itself
/// (--restart always).`, or that its tries are used up. `None`: it has none, or someone stopped it, and it stays down.
fn starts_again(c: &Container) -> Option<String> {
    let (rule, most) = match c.request.restart {
        RestartPolicy::No => return None,
        RestartPolicy::Always => ("always".to_owned(), 0),
        RestartPolicy::UnlessStopped => ("unless-stopped".to_owned(), 0),
        RestartPolicy::OnFailure { max_retries: 0 } => ("on-failure".to_owned(), 0),
        RestartPolicy::OnFailure { max_retries: n } => (format!("on-failure:{n}"), n),
    };
    let failed = c.exit_code.is_some_and(|code| code != 0);
    let asked = c.stopped_by.as_deref().is_some_and(|by| !by.is_empty());
    let down = c.phase == ContainerPhase::Exited;
    let times = |n: u32| count(n as usize, "time", "times");
    if down && !crate::restarting::is(c) {
        let used_up = failed && !asked && c.failures > most;
        return used_up.then(|| {
            let n = times(c.failures);
            format!("It failed {n} and is not started again (--restart {rule}).")
        });
    }
    let so_far = match c.failures {
        0 => "It".to_owned(),
        n => format!("It failed {} in the last minute and", times(n)),
    };
    let at_most = match most {
        0 => String::new(),
        n => format!(", at most {}", times(n)),
    };
    Some(format!(
        "{so_far} starts again by itself{at_most} (--restart {rule})."
    ))
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|f| f.to_ascii_uppercase().to_string() + chars.as_str())
        .unwrap_or_default()
}

fn sleep_facts(c: &Container, a: &About<'_>) -> Vec<Fact> {
    // The engine's default rule is no rule: a container run by hand is never taken from under its user
    // (doze-containers' `engine/sleep.rs`). Its label gives it one.
    let (rule, note) = match c.sleep {
        Sleep::After(secs) => (format!("after {} idle", span(u64::from(secs) * 1000)), ""),
        Sleep::Never => ("never".to_owned(), "its label says so"),
        Sleep::Default => (
            "not by itself".to_owned(),
            "--label dev.doze.sleep=<seconds> gives it a rule",
        ),
    };
    let mut out = vec![fact("Sleeps", rule, note, false)];
    if c.wakes > 0 {
        out.push(fact(
            "Woken",
            format!("{} since created", count(c.wakes as usize, "time", "times")),
            "",
            false,
        ));
    }
    if let Some(w) = &c.last_wake {
        out.push(fact(
            "Last woken by",
            format!(
                "{}, in {}",
                wake::said(w, Some(c), a.containers, &Invocation::DOZE),
                crate::format::took(w.took_ms)
            ),
            "",
            false,
        ));
    }
    out
}

fn vitals(c: &Container, images: &[ImageView]) -> Vec<Fact> {
    let memory = match Memory::of(c) {
        Memory::Now(b) => held(b),
        m @ Memory::Slept(_) => format!("0 now · {}", m.words()),
        Memory::Unknown => "-".to_owned(),
    };
    let image_note = images
        .iter()
        .find(|i| i.digest == c.image_digest)
        .map(|i| {
            format!(
                "{} · {}",
                i.platform,
                bytes(i.unique_bytes + i.shared_bytes)
            )
        })
        .unwrap_or_default();
    let mut out = vec![
        fact("Memory", memory, "", false),
        fact("Image", c.image.clone(), image_note, false),
    ];
    if let Some(h) = &c.health {
        let said = if container::is_awake(c) {
            h.clone()
        } else {
            format!("{h} at last check")
        };
        out.push(fact("Health", said, "", false));
    }
    out
}

fn shell(c: &Container, a: &About<'_>) -> Vec<Command> {
    let exec = a.inv.cmd(&format!("exec -it {} sh", c.name));
    match c.phase {
        ContainerPhase::Created | ContainerPhase::Exited => vec![Command {
            says: "It is stopped, and a shell needs it running. Start it first.".to_owned(),
            line: a.inv.cmd(&format!("start {}", c.name)),
        }],
        ContainerPhase::Asleep => vec![Command {
            says: format!(
                "Opens a shell in it. Running this wakes {}{}.",
                c.name,
                usually(a)
            ),
            line: exec,
        }],
        _ => vec![Command {
            says: "Opens a shell in it.".to_owned(),
            line: exec,
        }],
    }
}

/// The page of `c`.
#[must_use]
pub fn page(c: &Container, a: &About<'_>) -> Page {
    let row = container::Row::of(c, a.now_ms, a.here);
    let open = address::of(c, a.here).filter(|x| x.web).map(|x| x.copy);
    let card = match c.phase {
        ContainerPhase::Exited | ContainerPhase::Created => "Stopped".to_owned(),
        phase => capital(container::state_word(phase)),
    };
    let mut p = Page {
        name: c.name.clone(),
        mark: row.mark,
        state: row.state,
        sub: sub(c, a.now_ms),
        verbs: crate::stack::page_verbs(c, a.stack_off, verbs(c, a.here)),
        reach: reach(c, a.volumes, a.here),
        open,
        card,
        sentence: sentence(c, a),
        sleep: sleep_facts(c, a),
        vitals: vitals(c, a.images),
        shell: shell(c, a),
    };
    if a.stack_off {
        crate::stack::turned_off(&mut p, c);
    }
    p
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
