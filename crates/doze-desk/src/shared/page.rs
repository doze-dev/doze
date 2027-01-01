//! A shared container's page in Containers: who uses it, why it is awake, how to connect, and what it takes, for every
//! stack together. What touches other stacks is done here and in no stack's own pages.

use std::time::{Duration, SystemTime};

use doze_containers_view::format::bytes;
use doze_display::{self as words, Look as Word, plural};
use doze_projects::StackKey;

use super::{Shared, SharedAct, User, alone};
use crate::containers::settings::capital;
use crate::overview::Look;

/// The page.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedPage {
    /// What it is opened by, and what every act on it is asked with.
    pub key: String,
    /// Its name, which is its block at doze's own daemon too: whose log and journal the page's tabs read.
    pub name: String,
    pub image: String,
    pub look: Look,
    /// `shared · awake for 3m · 2 stacks use it`.
    pub lead: String,
    /// The head's buttons, then what its ⋯ holds.
    pub verbs: Vec<SharedAct>,
    pub menu: Vec<SharedAct>,
    /// `stacks here can read and change each other’s data`.
    pub used_sub: &'static str,
    pub used: Vec<UserRow>,
    pub why: Why,
    pub connect: Connect,
    /// The figure and what it is of: `64 MB`, `for all stacks`.
    pub memory: (String, &'static str),
    pub conns: (String, &'static str),
    /// What Activity says while it has no line.
    pub quiet: &'static str,
}

/// One stack in "Used by".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRow {
    pub stack: String,
    pub folder: String,
    /// `db.shop.doze:5432`: that stack's own name for it, or names; empty while it has none.
    pub at: String,
    /// Its stack runs: the dot before its name.
    pub running: bool,
    /// `no doze.hcl in this folder`, else nothing.
    pub note: &'static str,
    /// The stack to open, when the app knows it.
    pub open: Option<StackKey>,
}

/// Why it stands as it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Why {
    /// `Why it’s awake`.
    pub title: String,
    /// `12 open connections`, in a pill, and what stands beside it.
    pub pill: String,
    pub beside: &'static str,
    /// What happens next.
    pub then: String,
}

/// How to reach it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connect {
    pub address: String,
    pub data: &'static str,
}

fn user(u: &User, home: Option<&str>) -> UserRow {
    UserRow {
        stack: u.stack.clone(),
        folder: words::tilde(&u.dir, home).into_owned(),
        at: u.at.join(", "),
        running: u.running,
        note: if u.unwritten {
            "no doze.hcl in this folder"
        } else {
            ""
        },
        open: u.key.clone(),
    }
}

/// `2m`, `90s`: how long it sits idle first.
fn after(d: Duration) -> String {
    if d.as_secs().is_multiple_of(60) {
        words::ago(d)
    } else {
        format!("{}s", d.as_secs())
    }
}

/// When a shared one sleeps, as a stack's page says it.
#[must_use]
pub fn sleeps(idle: Duration) -> String {
    if idle.is_zero() {
        return "not by itself".to_owned();
    }
    format!(
        "after {} with no stack connected. Its data stays; the next connection wakes it.",
        after(idle)
    )
}

fn why(s: &Shared, look: Word, now: SystemTime) -> Why {
    let v = s.words();
    let conns = words::connections(&v);
    let quiet = |title: &str, then: String| Why {
        title: title.to_owned(),
        pill: String::new(),
        beside: "",
        then,
    };
    let again = "The next connection wakes it.";
    match look {
        Word::Awake | Word::Dozing if conns > 0 => Why {
            title: "Why it’s awake".to_owned(),
            pill: format!("{conns} open connection{}", plural(u64::from(conns))),
            beside: "from any stack; nothing else holds it",
            then: if v.idle_after.is_zero() {
                "It does not sleep by itself.".to_owned()
            } else {
                format!(
                    "When the last one closes it sleeps after {}. {again}",
                    after(v.idle_after)
                )
            },
        },
        Word::Awake | Word::Dozing => quiet(
            "Why it’s awake",
            match words::hint(&v, &alone(&v), now) {
                Some(h) => format!("Nobody is connected: it {h}. {again}"),
                None => format!("It started a moment ago and nobody is connected yet. {again}"),
            },
        ),
        Word::Waking => {
            let why = words::because(&v, &alone(&v), now);
            let said = if words::sets_up(&v) {
                format!("It is {why}.")
            } else {
                format!("Something connected: {why}.")
            };
            quiet("Why it’s waking", said)
        }
        Word::Waiting => quiet(
            "Why it’s waiting",
            format!(
                "Its data is new. It waits {}; then each starts again on the new data, and connections go through.",
                words::because(&v, &alone(&v), now)
            ),
        ),
        Word::Off => quiet(
            "Why it’s off",
            "It was turned off here. Connections are refused until it is turned on.".to_owned(),
        ),
        Word::Restarting => quiet(
            "Why it’s restarting",
            "doze’s own process for it stopped, and doze is bringing it back. A connection is refused until then."
                .to_owned(),
        ),
        Word::Stopped => quiet(
            "Why it’s stopped",
            "doze’s own process for it was stopped. The next app that needs it starts it, or start it here: its data is as it was."
                .to_owned(),
        ),
        Word::Unknown | Word::Failed | Word::Crashing | Word::Refused => not_well(s, look),
        _ if s.recorded => quiet(
            "Why it’s asleep",
            "No stack that uses it runs. It starts with the next one that does, or with Wake.".to_owned(),
        ),
        _ => quiet(
            "Why it’s asleep",
            format!("Nobody is connected. {again}"),
        ),
    }
}

/// Why nobody knows its state, or why it does not run though it should.
fn not_well(s: &Shared, look: Word) -> Why {
    let v = s.words();
    let error = words::shared_error(&v).trim_end_matches('.');
    let (title, then) = match look {
        Word::Unknown if s.recorded => (
            "Why its state is not known",
            "doze’s own process for it was killed, so it may still run. Wake it, or start a stack that uses it, and doze looks again.".to_owned(),
        ),
        Word::Unknown => (
            "Why its state is not known",
            "doze lost sight of the containers engine, and is looking for it again.".to_owned(),
        ),
        Word::Refused => (
            "Why it is not available",
            format!("{}.", capital(error)),
        ),
        _ if v.absent && error.is_empty() => (
            "Why it is not available",
            "It did not say why. Wake tries again.".to_owned(),
        ),
        _ if v.absent => (
            "Why it is not available",
            format!("{}. Wake tries again.", capital(error)),
        ),
        _ if error.is_empty() => (
            "Why it failed",
            "It did not say why. The next connection tries again.".to_owned(),
        ),
        _ => (
            "Why it failed",
            format!("{error}. The next connection tries again."),
        ),
    };
    Why {
        title: title.to_owned(),
        pill: String::new(),
        beside: "",
        then,
    }
}

/// Its memory and its connections, each with what the figure is of.
fn figures(s: &Shared, look: Word) -> [(String, &'static str); 2] {
    if look == Word::Unknown {
        return [("–".to_owned(), "not known"), ("–".to_owned(), "not known")];
    }
    let v = s.words();
    let ram = u64::try_from(s.view.ram).unwrap_or(0);
    let memory = if !words::awake_now(&v) {
        ("0 MB".to_owned(), "it holds none while it does not run")
    } else if ram > 0 {
        (bytes(ram), "for all stacks")
    } else {
        ("–".to_owned(), "not measured yet")
    };
    [
        memory,
        (words::connections(&v).to_string(), "all stacks together"),
    ]
}

/// The page of `s`. `home` is where `~` stands.
#[must_use]
pub fn page(s: &Shared, now: SystemTime, home: Option<&str>) -> SharedPage {
    let v = s.words();
    let look = words::look(&v);
    let awake = words::awake_now(&v);
    let for_ = v
        .started_at
        .filter(|_| awake)
        .map(|t| {
            format!(
                " for {}",
                words::ago(now.duration_since(t).unwrap_or_default())
            )
        })
        .unwrap_or_default();
    let n = s.users.len();
    let used = match n {
        0 => "no stack uses it".to_owned(),
        1 => "1 stack uses it".to_owned(),
        n => format!("{n} stacks use it"),
    };
    let (verbs, menu) = match look {
        Word::Awake | Word::Dozing | Word::Waking | Word::Waiting => (
            vec![SharedAct::Restart, SharedAct::Sleep],
            vec![SharedAct::Off, SharedAct::Reset],
        ),
        Word::Off => (vec![SharedAct::On], vec![SharedAct::Reset]),
        // doze's process for it is away: nobody is there to ask.
        Word::Restarting => (Vec::new(), Vec::new()),
        // One that only a stack asks for is started through that stack, and nothing else can be asked of it.
        Word::Stopped if s.known => (
            vec![SharedAct::Start],
            vec![SharedAct::Off, SharedAct::Reset],
        ),
        Word::Stopped => (vec![SharedAct::Start], Vec::new()),
        Word::Unknown | Word::Refused if !s.known => (Vec::new(), Vec::new()),
        _ => (
            vec![SharedAct::Wake],
            vec![SharedAct::Off, SharedAct::Reset],
        ),
    };
    let (verbs, mut menu) = (verbs, menu);
    if s.known && s.deletable() && look != Word::Restarting {
        menu.push(SharedAct::Delete);
    }
    let [memory, conns] = figures(s, look);
    SharedPage {
        key: s.key(),
        name: s.name.clone(),
        image: s.image.clone(),
        look: Look::of(look),
        lead: format!("shared · {}{for_} · {used}", look.word()),
        verbs,
        menu,
        used_sub: if n == 0 {
            ""
        } else {
            "stacks here can read and change each other’s data"
        },
        used: s.users.iter().map(|u| user(u, home)).collect(),
        why: why(s, look, now),
        connect: Connect {
            address: s.view.address.clone(),
            data: "kept when it sleeps, restarts or is updated",
        },
        memory,
        conns,
        quiet: "Nothing yet.",
    }
}
