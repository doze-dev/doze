//! What one can do to a shared container, and the questions asked first: its reset and its delete (every stack's data),
//! its sleep while it is in use, and what turning `shared` on or off starts with. They are the app's own confirmations
//! ([`crate::act::Dialog`]).

use doze_display::{self as words, plural};

use super::{Shared, User};
use crate::act::{Button, Dialog, Fact, Span, first_start};
use crate::overview::and_list;
use crate::view::StackView;

/// An act on a whole shared container: every stack that uses it feels it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SharedAct {
    Sleep,
    Wake,
    /// doze's daemon for them was stopped: it is started, and the container woken.
    Start,
    Restart,
    Off,
    On,
    /// Everything in it goes, whoever put it there.
    Reset,
    /// It goes with everything in it: only of one that no stack uses.
    Delete,
}

impl SharedAct {
    const ALL: [SharedAct; 8] = [
        SharedAct::Sleep,
        SharedAct::Wake,
        SharedAct::Start,
        SharedAct::Restart,
        SharedAct::Off,
        SharedAct::On,
        SharedAct::Reset,
        SharedAct::Delete,
    ];

    /// Its button.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            SharedAct::Sleep => "Sleep",
            SharedAct::Wake => "Wake",
            SharedAct::Start => "Start",
            SharedAct::Restart => "Restart",
            SharedAct::Off => "Turn off",
            SharedAct::On => "Turn on",
            SharedAct::Reset => "Reset…",
            SharedAct::Delete => "Delete…",
        }
    }

    /// The word a dialog's button carries for it.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            SharedAct::Sleep => "sleep",
            SharedAct::Wake => "wake",
            SharedAct::Start => "start",
            SharedAct::Restart => "restart",
            SharedAct::Off => "off",
            SharedAct::On => "on",
            SharedAct::Reset => "reset",
            SharedAct::Delete => "delete",
        }
    }

    /// The act a word names.
    #[must_use]
    pub fn of(word: &str) -> Option<SharedAct> {
        SharedAct::ALL.into_iter().find(|a| a.word() == word)
    }
}

pub(super) fn fact(k: &str, spans: Vec<Span>) -> Fact {
    Fact {
        k: k.to_owned(),
        spans,
        tone: "text".to_owned(),
    }
}

pub(super) fn says(k: &str, text: impl Into<String>) -> Fact {
    fact(k, vec![Span::plain(text)])
}

/// Names in bold, joined as a sentence joins them.
pub(super) fn bold<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<Span> {
    let all: Vec<&str> = names.into_iter().collect();
    let mut out = Vec::new();
    for (i, name) in all.iter().enumerate() {
        if i > 0 {
            out.push(Span::plain(if i + 1 == all.len() { " and " } else { ", " }));
        }
        out.push(Span::strong(*name));
    }
    out
}

/// How it starts when something it writes to is not doze's to delete.
const ON_WHAT_IS_LEFT: &str = "it starts on what is left; its old data may be there";

fn names(users: &[User]) -> impl Iterator<Item = &str> {
    users.iter().map(|u| u.stack.as_str())
}

/// A question that deletes what `plan` lists, and nothing else: the name typed, Cancel the default.
fn deletes(
    s: &Shared,
    act: SharedAct,
    (title, rest): (String, Vec<Fact>),
    plan: &words::Reset,
    go: &str,
) -> Dialog {
    let home = words::home();
    let mut facts = vec![match plan.deletes_said(home.as_deref()) {
        none if none.is_empty() => says("deletes", "there is nothing to delete"),
        all => fact(
            "deletes",
            vec![Span {
                text: all,
                strong: true,
                mono: true,
            }],
        ),
    }];
    facts.extend(rest);
    if !plan.leaves.is_empty() {
        facts.push(says("leaves", plan.leaves_said(home.as_deref())));
    }
    facts.push(fact(
        "way back",
        vec![Span::strong("none."), Span::plain(" There is no snapshot.")],
    ));
    let verb = if act == SharedAct::Delete {
        // Without `-v` its volumes stay.
        "rm -v"
    } else {
        act.word()
    };
    let command = format!("doze containers {verb} {} --yes", s.name);
    Dialog {
        kind: "reset".into(),
        needed: true,
        danger: true,
        title,
        agreed: Some(plan.agreed()),
        type_name: s.name.clone(),
        facts,
        buttons: vec![
            Button {
                danger: true,
                ..Button::run(format!("{go} {}", s.name), act.word(), &[&s.key()])
            },
            Button::cancel(),
        ],
        default: 1,
        foot: vec![format!("From a script: {command}")],
        command,
        ..Dialog::default()
    }
}

/// Resetting it: what `plan` lists goes, for every stack that uses it, and each makes its own again.
#[must_use]
pub fn reset_dialog(s: &Shared, plan: &words::Reset) -> Dialog {
    let n = s.users.len();
    let mut facts = Vec::new();
    if n > 0 && plan.empty {
        let mut data = vec![Span::plain("the data of ")];
        data.extend(bold(names(&s.users)));
        facts.push(fact("with it", data));
    }
    facts.extend([
        says("keeps", "its name, its address and its settings"),
        says(
            "stops",
            format!("{}, for every stack connected to it", s.name),
        ),
    ]);
    if !plan.empty {
        facts.push(says("then", ON_WHAT_IS_LEFT));
    } else if n > 0 {
        let whose: Vec<&str> = names(&s.users).collect();
        facts.push(says(
            "then",
            format!(
                "it starts empty, and the tasks of {} that need it run again",
                and_list(&whose)
            ),
        ));
    }
    let title = match n {
        _ if !plan.empty => format!("reset {} · it is not emptied", s.name),
        0 => format!("reset {} · this deletes everything in it", s.name),
        1 => format!("reset {} · this deletes the data of 1 stack", s.name),
        n => format!("reset {} · this deletes the data of {n} stacks", s.name),
    };
    deletes(s, SharedAct::Reset, (title, facts), plan, "Reset")
}

/// The word of the button that lets go of the projects its other targets name, before a delete is asked about.
pub const LET_GO: &str = "let-go";

/// Before a delete is asked about: a yes of its own to letting go of the projects that count as using it though their
/// folders have no doze.hcl. `None` when there is none, or a project that has one uses it.
#[must_use]
pub fn let_go_dialog(s: &Shared, home: Option<&str>) -> Option<Dialog> {
    let dirs = s.unwritten();
    if dirs.is_empty() || !s.deletable() {
        return None;
    }
    let whose: Vec<&str> = names(&s.users).collect();
    let whose = and_list(&whose);
    let one = dirs.len() == 1;
    let mut facts: Vec<Fact> = dirs
        .iter()
        .map(|dir| {
            let folder = Span {
                text: words::tilde(dir, home).into_owned(),
                strong: true,
                mono: true,
            };
            fact("lets go of", vec![folder])
        })
        .collect();
    let why = if one {
        "it has no doze.hcl now; that may be on another git branch"
    } else {
        "they have no doze.hcl now; those may be on another git branch"
    };
    facts.push(says("why", why));
    facts.push(says(
        "then",
        format!(
            "if {} back, {whose} {} a new, empty {}",
            if one { "it comes" } else { "they come" },
            if one { "gets" } else { "get" },
            s.name
        ),
    ));
    facts.push(says("next", "you are asked about what is deleted"));
    let mut targets = vec![s.key()];
    targets.extend(dirs);
    Some(Dialog {
        kind: LET_GO.into(),
        needed: true,
        title: format!(
            "delete {} · {whose} {} counts as using it",
            s.name,
            if one { "still" } else { "each still" }
        ),
        facts,
        buttons: vec![
            Button {
                verb: LET_GO.into(),
                targets,
                ..Button::run(format!("Let {whose} go"), LET_GO, &[])
            },
            Button::cancel(),
        ],
        default: 1,
        ..Dialog::default()
    })
}

/// Deleting one that no stack uses but those in the folders `lets_go`, to which a person said yes ([`let_go_dialog`]).
/// `needed` is false when another one does: it is not deleted from under it.
#[must_use]
pub fn delete_dialog(s: &Shared, plan: &words::Reset, lets_go: &[String]) -> Dialog {
    let again = if plan.empty {
        "a new, empty one"
    } else {
        "a new one on what is left"
    };
    let facts = vec![says(
        "then",
        format!("a stack that asks for {} again gets {again}", s.name),
    )];
    let gone: Vec<&str> = names(&s.users).collect();
    let title = if gone.is_empty() {
        format!("delete {} · no stack uses it", s.name)
    } else {
        format!("delete {} · it lets go of {}", s.name, and_list(&gone))
    };
    let mut d = Dialog {
        needed: s.users.iter().all(|u| lets_go.contains(&u.dir)),
        ..deletes(s, SharedAct::Delete, (title, facts), plan, "Delete")
    };
    if !lets_go.is_empty() {
        for b in d.buttons.iter_mut().filter(|b| !b.cancel) {
            b.targets.extend(lets_go.iter().cloned());
        }
        // `--yes` does not let go of a project: only a person at a terminal does.
        d.command = format!("doze containers rm -v {}", s.name);
        d.foot = vec![format!("At a terminal: {}, which asks the same", d.command)];
    }
    d
}

/// Before `act` (a sleep, a restart or an off) while somebody is connected, or while it sets itself up; `needed` is false else.
#[must_use]
pub fn sleep_dialog(s: &Shared, act: SharedAct) -> Dialog {
    let conns = words::connections(&s.words());
    let using = &s.users;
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
    let stops = matches!(act, SharedAct::Sleep | SharedAct::Restart | SharedAct::Off);
    let first = stops && words::in_first_start(&s.words());
    let mut facts = Vec::new();
    if conns > 0 {
        let open = format!("{conns} open connection{}", plural(u64::from(conns)));
        facts.push(says("closes", open));
    }
    if !using.is_empty() {
        let mut by = bold(names(using));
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
    let why = if conns > 0 {
        "it is in use"
    } else {
        "it may still be setting itself up"
    };
    let d = Dialog {
        kind: act.word().into(),
        needed: stops && (conns > 0 || first),
        title: format!("{word} {} · {why}", s.name),
        facts,
        buttons: vec![
            Button::run(press, act.word(), &[&s.key()]),
            Button::cancel(),
        ],
        default: 1,
        ..Dialog::default()
    };
    let cut = first.then(|| s.name.clone());
    first_start::told(d, cut.into_iter().collect())
}

/// A container of a stack's doze.hcl whose data does not come with it: `shared` was turned on or off, or
/// `shared_name` changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turned {
    pub name: String,
    /// The shared container's name while `shared`, else the image.
    pub what: String,
    /// `shared = true` now; else it is the stack's own now.
    pub shared: bool,
}

/// What each of `turned` starts with, and where the old data is.
pub(super) fn turned_facts(st: &StackView, turned: &[Turned]) -> Vec<Fact> {
    let me = st.name.as_str();
    let starts = turned
        .iter()
        .map(|t| {
            if t.shared {
                format!(
                    "what the shared {} holds, for every stack that uses it",
                    t.what
                )
            } else {
                format!("an empty {} of {me}’s own", t.what)
            }
        })
        .collect::<Vec<_>>()
        .join("; ");
    let mut facts = vec![
        says("starts with", starts),
        says("keeps", format!("{me}’s old data, listed in Containers")),
    ];
    if turned.iter().all(|t| !t.shared) {
        facts = vec![
            facts.remove(0),
            says("keeps", "the shared one and everything in it"),
        ];
    }
    let needs = |n: &String| turned.iter().any(|t| t.name == *n);
    if st
        .instances
        .iter()
        .any(|i| i.kind == "task" && i.needs.iter().any(needs))
    {
        let them = if turned.len() > 1 { "them" } else { "it" };
        facts.push(says("then", format!("{me}’s tasks that need {them} run")));
    }
    facts
}

/// Before a stack starts with `turned`: its data does not move.
#[must_use]
pub fn turned_dialog(st: &StackView, turned: &[Turned]) -> Dialog {
    let names: Vec<&str> = turned.iter().map(|t| t.name.as_str()).collect();
    let many = turned.len() > 1;
    let now = match (
        turned.iter().all(|t| t.shared),
        turned.iter().all(|t| !t.shared),
        many,
    ) {
        (true, ..) => "now shared",
        (_, true, false) => "now its own container",
        (_, true, true) => "now their own containers",
        _ => "changed",
    };
    Dialog {
        kind: "turned".into(),
        needed: !turned.is_empty(),
        title: format!(
            "{} {} {now} · {} data does not move",
            and_list(&names),
            if many { "are" } else { "is" },
            if many { "their" } else { "its" },
        ),
        facts: turned_facts(st, turned),
        stack: true,
        buttons: vec![
            Button::run("Restart the stack", "restart", &[]),
            Button::cancel(),
        ],
        default: 1,
        ..Dialog::default()
    }
}

/// What a stack's page says to `verb` on a container it shares, which every other stack would feel: where it is done.
#[must_use]
pub fn refused(name: &str, verb: doze_control::Verb) -> String {
    use doze_control::Verb;
    let what = match verb {
        Verb::Reset => "reset it",
        Verb::Sleep => "sleep it",
        Verb::Restart => "restart it",
        Verb::Off => "turn it off",
        Verb::On => "turn it on",
        Verb::Wake | Verb::Up => {
            return format!(
                "{name} is shared with other stacks: a connection wakes it, or wake it in Containers"
            );
        }
        Verb::Pin | Verb::Task | Verb::Sync => "see it",
    };
    format!("{name} is shared with other stacks: {what} in Containers")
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
