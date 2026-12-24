//! A shared container's page in Containers: who uses it, why it is awake, how to connect, and what it takes, for every
//! stack together. What touches other stacks is done here and in no stack's own pages.

use std::time::{Duration, SystemTime};

use doze_containers_view::format::bytes;
use doze_display::{self as words, Look as Word, Part, plural};
use doze_projects::StackKey;

use super::{Shared, SharedAct, User, alone, user_of};
use crate::overview::Look;

/// The page.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedPage {
    /// What it is opened by.
    pub image: String,
    pub name: String,
    /// Its block at doze's own daemon, whose log and journal the page's tabs read.
    pub block: String,
    pub look: Look,
    /// `shared · awake for 3m · 2 stacks use it`.
    pub lead: String,
    /// The head's buttons, then what its ⋯ holds.
    pub verbs: Vec<SharedAct>,
    pub menu: Vec<SharedAct>,
    /// `each stack has a database, a user and a password of its own here`.
    pub used_sub: &'static str,
    pub used: Vec<UserRow>,
    pub why: Why,
    pub connect: Connect,
    /// The figure and what it is of: `64 MB`, `for all stacks`.
    pub memory: (String, &'static str),
    pub conns: (String, &'static str),
}

/// One stack in "Used by".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserRow {
    pub stack: String,
    pub folder: String,
    /// Its stack runs: the dot before its name.
    pub running: bool,
    /// `ready`, `folder is gone, data kept`, and the tone it is drawn in.
    pub said: String,
    pub tone: &'static str,
    pub act: Option<Act>,
}

/// What a row of "Used by" does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    /// Open its stack.
    Open(StackKey),
    /// Delete the data of the stack in this folder, for good.
    Delete { stack: String, dir: String },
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
    pub sub: &'static str,
    pub address: String,
    /// Who its owner's URL signs in as, when it has one.
    pub user: String,
    pub data: &'static str,
}

fn user(u: &User, home: Option<&str>) -> UserRow {
    let (said, tone): (String, _) = match u.part {
        _ if u.gone => ("folder is gone, data kept".into(), "warn"),
        Part::Made => ("ready".into(), "good"),
        Part::Waiting => ("not made yet".into(), "dim"),
        Part::Resetting => ("being reset".into(), "cool"),
        Part::Failed => (words::first_line(&u.why).to_owned(), "bad"),
    };
    UserRow {
        stack: u.stack.clone(),
        folder: words::tilde(&u.dir, home).into_owned(),
        running: u.running && !u.gone,
        said,
        tone,
        act: if u.gone {
            Some(Act::Delete {
                stack: u.stack.clone(),
                dir: u.dir.clone(),
            })
        } else {
            u.key.clone().map(Act::Open)
        },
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
        Word::Waking => quiet(
            "Why it’s waking",
            format!("Something connected: {}.", words::because(&v, &alone(&v), now)),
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
        Word::Failed | Word::Crashing => quiet(
            "Why it failed",
            match words::first_line(&s.view.last_error) {
                "" => "Its log says why. The next connection tries again.".to_owned(),
                e => format!("{e}. The next connection tries again."),
            },
        ),
        _ => quiet(
            "Why it’s asleep",
            format!("Nobody is connected. {again}"),
        ),
    }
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
    let n = s.using().count();
    let used = match n {
        0 => "no stack uses it".to_owned(),
        1 => "1 stack uses it".to_owned(),
        n => format!("{n} stacks use it"),
    };
    let (verbs, menu) = match look {
        Word::Awake | Word::Dozing | Word::Waking => (
            vec![SharedAct::Restart, SharedAct::Sleep],
            vec![SharedAct::Off, SharedAct::Reset],
        ),
        Word::Off => (vec![SharedAct::On], vec![SharedAct::Reset]),
        // doze's process for it is away: nobody is there to ask.
        Word::Restarting => (Vec::new(), Vec::new()),
        _ => (
            vec![SharedAct::Wake],
            vec![SharedAct::Off, SharedAct::Reset],
        ),
    };
    let ram = u64::try_from(s.view.ram).unwrap_or(0);
    let conns = words::connections(&v);
    SharedPage {
        image: s.image.clone(),
        name: s.name.clone(),
        block: s.block.clone(),
        look: Look::of(look),
        lead: format!("shared · {}{for_} · {used}", look.word()),
        verbs,
        menu,
        used_sub: if s.signs_in() {
            "each stack has a database, a user and a password of its own here"
        } else {
            "each stack has a part of its own here"
        },
        used: s.users.iter().map(|u| user(u, home)).collect(),
        why: why(s, look, now),
        connect: Connect {
            sub: if s.signs_in() {
                "as the server’s owner; a stack’s own URL is on its page"
            } else {
                "a stack’s own URL is on its page"
            },
            address: s.view.address.clone(),
            user: user_of(&s.view.url).unwrap_or_default().to_owned(),
            data: "kept when it sleeps, restarts or is updated",
        },
        memory: if awake && ram > 0 {
            (bytes(ram), "for all stacks")
        } else if awake {
            ("–".to_owned(), "not measured yet")
        } else {
            ("0 MB".to_owned(), "it holds none while it does not run")
        },
        conns: (conns.to_string(), "all stacks together"),
    }
}
