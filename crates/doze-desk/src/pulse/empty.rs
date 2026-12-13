//! Home with nothing to show yet, or nothing running: the first run (the promise, a few real commands, three ways in
//! and this Mac's checklist), only containers and no stack, and every stack stopped. The checklist is the first-run
//! steps the app really performs (`containers::first_run`) and doctor's names checks; a step that is not built is
//! not listed.

use crate::containers::first_run::{State, Step};
use crate::library::Check;

/// Which empty Home.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Empty {
    /// No stack and no container.
    FirstRun,
    /// Containers, and no stack yet.
    ContainersOnly,
    /// Stacks, none of them up.
    AllStopped,
}

/// Which empty Home, if any: `stacks` known, `up` of them running, `containers` the engine holds.
#[must_use]
pub fn empty(stacks: usize, up: usize, containers: usize) -> Option<Empty> {
    match (stacks, up, containers) {
        (0, _, 0) => Some(Empty::FirstRun),
        (0, _, _) => Some(Empty::ContainersOnly),
        (_, 0, _) => Some(Empty::AllStopped),
        _ => None,
    }
}

/// The first run's promise.
pub const PROMISE: &str = "Your whole dev stack, asleep until something uses it.";
/// What it means.
pub const PROMISE_LINE: &str = "Databases, queues, cloud APIs and your own apps, from one doze.hcl. Each wakes on its \
first connection and sleeps when nothing is connected.";
/// The commands the first run shows: real ones, each with what it does as a comment (no output is made up).
pub const EXAMPLE: [(&str, &str); 3] = [
    ("doze up", "in a folder with a doze.hcl: everything asleep"),
    (
        "psql postgres://db.shop.doze/shop",
        "db wakes on this connection",
    ),
    ("doze why db", "what woke it, and how long that took"),
];
/// The drop zone.
pub const DROP: &str = "Or drop a project folder anywhere in this window.";

/// What a way in does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    OpenFolder,
    NewStack,
    /// Copies the command.
    RunContainer,
}

/// A way in, as a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WayCard {
    pub way: Way,
    pub title: &'static str,
    pub detail: String,
    /// `⌘O`, or what a click does.
    pub key: String,
    /// The command a click copies (shown whole in the terminal above the cards, never cut on a card).
    pub copies: Option<String>,
}

/// The terminal's lines: [`EXAMPLE`], and the container invitation's command when an engine is there to run it.
#[must_use]
pub fn example(invite: &crate::containers::glance::Invite, engine: bool) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = EXAMPLE
        .iter()
        .map(|(c, n)| ((*c).to_owned(), (*n).to_owned()))
        .collect();
    if engine && !invite.address.is_empty() {
        out.push((
            invite.command.clone(),
            format!("any image; this one answers at {}", invite.address),
        ));
    }
    out
}

/// The three ways in; `invite` is the containers' invitation (its command and the address it gets); `engine`: one
/// answers, so a container can run now.
#[must_use]
pub fn ways(invite: &crate::containers::glance::Invite, engine: bool) -> Vec<WayCard> {
    let detail = match (engine, invite.address.is_empty()) {
        (false, _) => {
            "Any image, once a container engine runs here; Doze does not install one yet."
                .to_owned()
        }
        (true, true) => "Any image; it sleeps when idle, as a stack's services do.".to_owned(),
        (true, false) => format!("Any image; it gets a name: {}.", invite.address),
    };
    vec![
        WayCard {
            way: Way::OpenFolder,
            title: "Open a project",
            detail: "A folder with a doze.hcl, or an app's folder: Doze reads what it uses and writes one."
                .to_owned(),
            key: "⌘O".to_owned(),
            copies: None,
        },
        WayCard {
            way: Way::NewStack,
            title: "New stack",
            detail: "Pick a folder and what it runs; Doze writes its doze.hcl.".to_owned(),
            key: "⌘N".to_owned(),
            copies: None,
        },
        WayCard {
            way: Way::RunContainer,
            title: "Run a container",
            detail,
            key: if engine { "Click to copy the command" } else { "Show the engine" }.to_owned(),
            copies: engine.then(|| invite.command.clone()),
        },
    ]
}

/// What a step of the checklist offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacOffer {
    /// The machine's one-password setup (names, https, the network daemon).
    SetUp,
    /// Look again: only where looking again can find something new.
    Again,
    /// The Engine page's Docker card.
    ShowHow,
    /// The machine's checks in Settings, with doctor's own words.
    Details,
}

impl MacOffer {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            MacOffer::SetUp => "Set up…",
            MacOffer::Again => "Try again",
            MacOffer::ShowHow => "Show how",
            MacOffer::Details => "Details",
        }
    }

    /// The primary button: only an action that changes something.
    #[must_use]
    pub const fn primary(self) -> bool {
        matches!(self, MacOffer::SetUp)
    }
}

/// How a step stands, as its mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Done,
    /// A first step still to take.
    Ahead,
    Working,
    /// A fact about this Mac, not a step to take.
    Note,
}

/// One line of the checklist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacStep {
    pub title: &'static str,
    pub mark: Mark,
    pub detail: String,
    pub offers: Vec<MacOffer>,
}

/// The checklist and how far along it is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mac {
    /// `3 first steps` before any is done, `2 of 3 done`, `Ready`.
    pub ready: String,
    pub done: usize,
    /// Of the steps to take (notes are not counted).
    pub of: usize,
    pub steps: Vec<MacStep>,
}

fn mac_step(
    title: &'static str,
    mark: Mark,
    detail: impl Into<String>,
    offers: Vec<MacOffer>,
) -> MacStep {
    MacStep {
        title,
        mark,
        detail: detail.into(),
        offers,
    }
}

/// The names step: doctor's names checks, all in place or a one-time setup ahead.
fn names(checks: &[Check]) -> Option<MacStep> {
    let ours: Vec<&Check> = checks.iter().filter(|c| c.section == "names").collect();
    let title = ".doze names and https";
    if let Some(off) = ours.iter().find(|c| c.off) {
        return Some(mac_step(title, Mark::Note, off.text.clone(), Vec::new()));
    }
    if ours.is_empty() {
        return None;
    }
    Some(if ours.iter().any(|c| !c.ok) {
        mac_step(
            title,
            Mark::Ahead,
            "Names need a one-time setup (admin password).",
            vec![MacOffer::SetUp, MacOffer::Details],
        )
    } else {
        mac_step(
            title,
            Mark::Done,
            ours.iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join(" · "),
            Vec::new(),
        )
    })
}

/// The command line: a build that carries none is a fact, not a failure.
fn cli(s: &Step) -> MacStep {
    let title = "Command line";
    match s.state {
        State::Done => mac_step(title, Mark::Done, s.detail.clone(), Vec::new()),
        State::Failed if s.detail.contains("this build does not") => mac_step(
            title,
            Mark::Note,
            "This build of the app carries none; Doze.app does.",
            Vec::new(),
        ),
        _ => mac_step(title, Mark::Ahead, s.detail.clone(), vec![MacOffer::Again]),
    }
}

/// The engine: none yet, or one set up and stopped, is a fact; one that stopped answering is worth a look again.
fn engine(s: &Step) -> MacStep {
    let title = "Container engine";
    match s.state {
        State::Done => mac_step(title, Mark::Done, s.detail.clone(), Vec::new()),
        State::Working | State::NotBuilt => {
            mac_step(title, Mark::Working, s.detail.clone(), Vec::new())
        }
        State::Failed if s.detail.contains("does not install") => mac_step(
            title,
            Mark::Note,
            "None yet. Doze does not install one; containers wait until there is one.",
            vec![MacOffer::ShowHow],
        ),
        State::Failed if s.detail.contains("set up and not running") => mac_step(
            title,
            Mark::Done,
            "Set up; it starts when a container is run.",
            Vec::new(),
        ),
        State::Failed => mac_step(title, Mark::Ahead, s.detail.clone(), vec![MacOffer::Again]),
    }
}

/// Where docker points: waits for the engine; pointing elsewhere shows how.
fn docker(s: &Step) -> MacStep {
    let title = "docker";
    match s.state {
        State::Done => mac_step(title, Mark::Done, s.detail.clone(), Vec::new()),
        State::Working | State::NotBuilt => {
            mac_step(title, Mark::Working, s.detail.clone(), Vec::new())
        }
        State::Failed => mac_step(
            title,
            Mark::Ahead,
            s.detail.clone(),
            vec![MacOffer::ShowHow],
        ),
    }
}

/// This Mac: the command line, the names, the engine, where docker points, in plain words; doctor's own words are
/// one click away (Details).
#[must_use]
pub fn mac(first: &[Step], checks: &[Check]) -> Mac {
    let by = |t: &str| {
        first
            .iter()
            .find(|s| s.title == t && s.state != State::NotBuilt)
    };
    let mut steps: Vec<MacStep> = by("Find Doze's command line")
        .map(cli)
        .into_iter()
        .collect();
    steps.extend(names(checks));
    steps.extend(by("Find the containers engine").map(engine));
    steps.extend(by("See where docker points").map(docker));
    let done = steps.iter().filter(|s| s.mark == Mark::Done).count();
    let of = steps.iter().filter(|s| s.mark != Mark::Note).count();
    let ready = match done {
        _ if of == 0 => String::new(),
        0 => format!("{of} first steps"),
        d if d == of => "Ready".to_owned(),
        d => format!("{d} of {of} done"),
    };
    Mac {
        ready,
        done,
        of,
        steps,
    }
}

/// What the app itself costs, under the checklist: `Doze itself uses 254 MB now.`; nothing before it is read.
#[must_use]
pub fn own_line(own: crate::containers::status::Own) -> Option<String> {
    own.bytes.map(|b| {
        format!(
            "Doze itself uses {} now.",
            doze_display::mb(i64::try_from(b).unwrap_or(i64::MAX))
        )
    })
}
