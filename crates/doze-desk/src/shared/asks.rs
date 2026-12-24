//! What one can do to a shared container, and the questions asked first: its reset (every stack's data), one stack's
//! part of it, its sleep while it is in use, and what turning `shared` on or off starts with. They are the app's own
//! confirmations ([`crate::act::Dialog`]).

use doze_display::{self as words, plural};

use super::{Shared, User, called, short};
use crate::act::{Button, Dialog, Fact, Span};
use crate::overview::and_list;
use crate::view::StackView;

/// An act on a whole shared container: every stack that uses it feels it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SharedAct {
    Sleep,
    Wake,
    Restart,
    Off,
    On,
    /// Every stack's data in it goes.
    Reset,
}

impl SharedAct {
    /// Its button.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            SharedAct::Sleep => "Sleep",
            SharedAct::Wake => "Wake",
            SharedAct::Restart => "Restart",
            SharedAct::Off => "Turn off",
            SharedAct::On => "Turn on",
            SharedAct::Reset => "Reset…",
        }
    }

    /// The word a dialog's button carries for it.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            SharedAct::Sleep => "sleep",
            SharedAct::Wake => "wake",
            SharedAct::Restart => "restart",
            SharedAct::Off => "off",
            SharedAct::On => "on",
            SharedAct::Reset => "reset",
        }
    }

    /// The act a word names.
    #[must_use]
    pub fn of(word: &str) -> Option<SharedAct> {
        [
            SharedAct::Sleep,
            SharedAct::Wake,
            SharedAct::Restart,
            SharedAct::Off,
            SharedAct::On,
            SharedAct::Reset,
        ]
        .into_iter()
        .find(|a| a.word() == word)
    }
}

/// The word the button that deletes one stack's data carries; its target is that stack's folder.
pub const FORGET: &str = "forget";

/// One stack's part of the shared container of `image`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartAt {
    pub image: String,
    pub stack: String,
    pub dir: String,
}

fn fact(k: &str, spans: Vec<Span>) -> Fact {
    Fact {
        k: k.to_owned(),
        spans,
        tone: "text".to_owned(),
    }
}

fn says(k: &str, text: impl Into<String>) -> Fact {
    fact(k, vec![Span::plain(text)])
}

fn no_way_back() -> Fact {
    fact(
        "way back",
        vec![Span::strong("none."), Span::plain(" There is no snapshot.")],
    )
}

/// Names in bold, joined as a sentence joins them; `note` adds what stands after one.
fn bold<'a>(names: impl IntoIterator<Item = &'a User>, note: impl Fn(&User) -> &str) -> Vec<Span> {
    let all: Vec<&User> = names.into_iter().collect();
    let mut out = Vec::new();
    for (i, u) in all.iter().enumerate() {
        if i > 0 {
            out.push(Span::plain(if i + 1 == all.len() { " and " } else { ", " }));
        }
        out.push(Span::strong(&u.stack));
        let n = note(u);
        if !n.is_empty() {
            out.push(Span::plain(n));
        }
    }
    out
}

/// A question that deletes: the name typed, Cancel the default.
fn deletes(title: String, name: &str, facts: Vec<Fact>, command: String, go: Button) -> Dialog {
    Dialog {
        kind: "reset".into(),
        needed: true,
        danger: true,
        title,
        type_name: name.to_owned(),
        facts,
        buttons: vec![Button { danger: true, ..go }, Button::cancel()],
        default: 1,
        foot: vec![format!("From a script: {command}")],
        command,
        ..Dialog::default()
    }
}

/// What one stack's part is called in a sentence: `database` when its URL signs in to one, else `data`.
fn part_word(url: &str) -> &'static str {
    part_called(super::user_of(url).is_some())
}

/// [`part_word`], where it is known whether each stack signs in to its own.
fn part_called(signs_in: bool) -> &'static str {
    if signs_in { "database" } else { "data" }
}

/// `reset postgres` in a stack: its own part alone. `s` is the container as every stack shares it, when doze's own
/// daemon says it; `name` is what the stack calls it.
#[must_use]
pub fn reset_part_dialog(st: &StackView, name: &str, s: Option<&Shared>) -> Dialog {
    let Some(v) = st.instance(name) else {
        return Dialog::default();
    };
    let me = st.name.as_str();
    let (what, part) = (called(&v.shared), part_word(&v.url));
    let needs = |tasks: bool| -> Vec<&str> {
        st.instances
            .iter()
            .filter(|i| (i.kind == "task") == tasks && i.needs.iter().any(|n| n == name))
            .map(|i| i.name.as_str())
            .collect()
    };
    let (apps, tasks) = (needs(false), needs(true));
    let others: Vec<&User> = s
        .map(|s| s.users.iter().filter(|u| u.dir != st.dir).collect())
        .unwrap_or_default();
    let mut keeps = bold(others.iter().copied(), |_| "’s");
    if keeps.is_empty() {
        keeps.push(Span::plain(format!("{me}’s password")));
    } else if part == "database" {
        keeps.push(Span::plain(format!(" data, and {me}’s password")));
    } else {
        keeps.push(Span::plain(" data"));
    }
    let mut facts = vec![
        fact(
            "deletes",
            vec![
                Span::strong(me),
                Span::plain(format!("’s {part} in the shared {what}")),
            ],
        ),
        fact("keeps", keeps),
    ];
    if !apps.is_empty() {
        facts.push(says("stops", apps.join(", ")));
    }
    let empty = if part == "database" {
        "an empty database"
    } else {
        "no data"
    };
    let (they, start) = match apps.len() {
        0 => (me, "starts"),
        1 => ("it", "starts again"),
        _ => ("they", "start again"),
    };
    let migrations = if tasks.is_empty() {
        String::new()
    } else {
        let whose = if apps.len() == 1 { "its" } else { "their" };
        let whose = if apps.is_empty() { "its" } else { whose };
        format!(", and {whose} migrations run")
    };
    facts.push(says(
        "then",
        format!("{they} {start} on {empty}{migrations}"),
    ));
    facts.push(no_way_back());
    deletes(
        format!("reset {name} · this deletes {me}’s data"),
        name,
        facts,
        words::reset_command(name),
        Button::run(format!("Reset {name}"), "reset", &[name]),
    )
}

/// Deleting the data of a stack whose folder is gone, for good.
#[must_use]
pub fn forget_dialog(s: &Shared, u: &User) -> Dialog {
    let part = part_called(s.signs_in);
    let others: Vec<&User> = s.users.iter().filter(|x| x.dir != u.dir).collect();
    let mut facts = vec![fact(
        "deletes",
        vec![
            Span::strong(&u.stack),
            Span::plain(format!("’s {part} in the shared {}", called(&s.image))),
        ],
    )];
    if !others.is_empty() {
        let mut keeps = bold(others.iter().copied(), |_| "’s");
        keeps.push(Span::plain(" data"));
        facts.push(fact("keeps", keeps));
    }
    facts.push(says(
        "then",
        format!(
            "{} is not listed here any more; if its folder comes back it starts empty",
            u.stack
        ),
    ));
    facts.push(no_way_back());
    deletes(
        format!("delete {}’s data · its folder is gone", u.stack),
        &u.stack,
        facts,
        format!("doze containers reset {} --for {} --yes", s.image, u.stack),
        Button::run(format!("Delete {}’s data", u.stack), FORGET, &[&u.dir]),
    )
}

/// Resetting the whole container: everybody's data.
#[must_use]
pub fn reset_all_dialog(s: &Shared) -> Dialog {
    let what = called(&s.image);
    let n = s.users.len();
    let running: Vec<&str> = s
        .using()
        .filter(|u| u.running)
        .map(|u| u.stack.as_str())
        .collect();
    let mut data = vec![Span::plain("the data of ")];
    data.extend(bold(&s.users, |u| {
        if u.gone { " (its folder is gone)" } else { "" }
    }));
    if s.users.is_empty() {
        data = vec![Span::plain("everything in it")];
    }
    let mut facts = vec![
        fact("deletes", data),
        says("keeps", "nothing; each stack’s part is made again, empty"),
        says("stops", format!("{what}, for every stack connected to it")),
    ];
    if !running.is_empty() {
        facts.push(says(
            "then",
            format!(
                "what runs in {} fails until you restart it",
                and_list(&running)
            ),
        ));
    }
    facts.push(no_way_back());
    let title = match n {
        0 => format!("reset {} · this deletes data", s.name),
        1 => format!("reset {} · this deletes the data of 1 stack", s.name),
        n => format!("reset {} · this deletes the data of {n} stacks", s.name),
    };
    deletes(
        title,
        &s.name,
        facts,
        format!("doze containers reset {} --yes", s.image),
        Button::run(
            format!("Reset {}", s.name),
            SharedAct::Reset.word(),
            &[&s.image],
        ),
    )
}

/// Before `act` (a sleep, a restart or an off) while somebody is connected; `needed` is false when nobody is.
#[must_use]
pub fn sleep_dialog(s: &Shared, act: SharedAct) -> Dialog {
    let conns = words::connections(&s.words());
    let using: Vec<&User> = s.using().collect();
    let running = using.iter().filter(|u| u.running).count();
    let (word, press, then) = match act {
        SharedAct::Restart => (
            "restart",
            "Restart it",
            "it is back in a few seconds; what does not connect again by itself stays without it",
        ),
        SharedAct::Off => (
            "turn off",
            "Turn it off",
            "nothing wakes it until you turn it on here; what uses it fails to connect",
        ),
        _ => (
            "sleep",
            "Sleep it",
            if using.len() == 1 {
                "it wakes again when that stack connects"
            } else {
                "it wakes again when one of them connects"
            },
        ),
    };
    let mut facts = vec![says(
        "closes",
        format!("{conns} open connection{}", plural(u64::from(conns))),
    )];
    if !using.is_empty() {
        let mut by = bold(using.iter().copied(), |_| "");
        by.push(Span::plain(match (using.len(), running) {
            (1, 1) => ", running".to_owned(),
            (2, 2) => ", both running".to_owned(),
            (n, r) if n == r => ", all running".to_owned(),
            (_, 0) => ", not running".to_owned(),
            (_, r) => format!(", {r} running"),
        }));
        facts.push(fact("used by", by));
    }
    facts.push(says("then", then));
    facts.push(says("keeps", "all data"));
    Dialog {
        kind: act.word().into(),
        needed: conns > 0 && matches!(act, SharedAct::Sleep | SharedAct::Restart | SharedAct::Off),
        title: format!("{word} {} · it is in use", s.name),
        facts,
        buttons: vec![
            Button::run(press, act.word(), &[&s.image]),
            Button::cancel(),
        ],
        default: 1,
        ..Dialog::default()
    }
}

/// A container of a stack's doze.hcl that would start empty: `shared` was turned on or off, or its image changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turned {
    pub name: String,
    pub image: String,
    /// `shared = true` now; else it is the stack's own now.
    pub shared: bool,
}

/// Before a stack starts with `turned`: each of them has none of the stack's data.
#[must_use]
pub fn turned_dialog(st: &StackView, turned: &[Turned]) -> Dialog {
    let me = st.name.as_str();
    let names: Vec<&str> = turned.iter().map(|t| t.name.as_str()).collect();
    let (many, on) = (turned.len() > 1, turned.iter().all(|t| t.shared));
    let off = turned.iter().all(|t| !t.shared);
    let title = format!(
        "{} {} {} · {} empty",
        and_list(&names),
        if many { "are" } else { "is" },
        match (on, off, many) {
            (true, ..) => "now shared",
            (_, true, false) => "now its own container",
            (_, true, true) => "now their own containers",
            _ => "changed",
        },
        if many { "they start" } else { "it starts" },
    );
    let part = |t: &Turned| st.instance(&t.name).map_or("data", |v| part_word(&v.url));
    let starts = turned
        .iter()
        .map(|t| {
            let what = if part(t) == "database" {
                "an empty database"
            } else {
                "no data"
            };
            if t.shared {
                format!("{what} in the shared {}", short(&t.image))
            } else {
                format!("{what} in a {} of {me}’s own", short(&t.image))
            }
        })
        .collect::<Vec<_>>()
        .join("; ");
    let tasks = st
        .instances
        .iter()
        .any(|i| i.kind == "task" && i.needs.iter().any(|n| names.contains(&n.as_str())));
    let mut facts = vec![
        says("starts with", starts),
        says("keeps", format!("{me}’s old data, listed in Containers")),
    ];
    if tasks {
        facts.push(says(
            "then",
            format!(
                "{me}’s migrations run on the new one{}",
                if many { "s" } else { "" }
            ),
        ));
    }
    Dialog {
        kind: "turned".into(),
        needed: !turned.is_empty(),
        title,
        facts,
        stack: true,
        buttons: vec![Button::run("Start empty", "restart", &[]), Button::cancel()],
        default: 1,
        ..Dialog::default()
    }
}

/// What a stack's page says to `verb` on a container it shares, which every other stack would feel: where it is
/// done. `None` for its reset, which deletes this stack's own part alone and is asked here.
#[must_use]
pub fn refused(name: &str, verb: doze_control::Verb) -> Option<String> {
    use doze_control::Verb;
    let what = match verb {
        Verb::Reset => return None,
        Verb::Sleep => "sleep it",
        Verb::Restart => "restart it",
        Verb::Off => "turn it off",
        Verb::On => "turn it on",
        Verb::Wake | Verb::Up => {
            return Some(format!(
                "{name} is shared with other stacks: a connection wakes it, or wake it in Containers"
            ));
        }
        Verb::Pin | Verb::Task | Verb::Sync => {
            return Some(format!(
                "{name} is shared with other stacks: see it in Containers"
            ));
        }
    };
    Some(format!(
        "{name} is shared with other stacks: {what} in Containers"
    ))
}

/// What Sleep all leaves, said once it is asked: `postgres and redis are shared with other stacks, so they stay as
/// they are`. `None` in a stack that shares nothing that is awake.
#[must_use]
pub fn left_alone(st: &StackView) -> Option<String> {
    let snap = st.words();
    let names: Vec<&str> = snap
        .instances
        .iter()
        .filter(|v| v.shared.is_some() && words::awake_now(v))
        .map(|v| v.name.as_str())
        .collect();
    match names.as_slice() {
        [] => None,
        [one] => Some(format!(
            "{one} is shared with other stacks, so it stays awake; it sleeps when no stack is connected"
        )),
        many => Some(format!(
            "{} are shared with other stacks, so they stay awake; each sleeps when no stack is connected",
            and_list(many)
        )),
    }
}
