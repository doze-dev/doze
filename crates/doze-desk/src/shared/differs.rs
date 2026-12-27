//! A stack that asks for a shared container with other settings than it runs with, while other stacks use it: refused
//! before anything is stopped, with the ways out; and the question whether to change it for all of them. Settings are
//! named, never quoted: a value of `env` may be a password. The refusal's words are doze.hcl's own (`doze_config::Differs`).

use doze_control::{DiffersView, UnseenVolume};

use super::Turned;
use super::asks::{bold, fact, says, turned_facts};
use crate::act::{Button, CHANGE_AS, Dialog, Fact, LEAVE_AS, Span, StackAction};
use crate::overview::and_list;
use crate::view::StackView;

/// One shared container a stack cannot have as its doze.hcl asks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Differs {
    /// The stack's block.
    pub block: String,
    /// The shared container.
    pub name: String,
    /// Who else uses it, and the names of the settings that differ.
    pub why: doze_config::Differs,
    /// The same as the daemon said it, which goes back with a yes.
    pub shown: DiffersView,
}

impl From<DiffersView> for Differs {
    fn from(mut v: DiffersView) -> Differs {
        // Should a daemon ever send a value, it stops here.
        let name = |s: &String| s.split('=').next().unwrap_or_default().trim().to_owned();
        v.why.settings = v.why.settings.iter().map(name).collect();
        Differs {
            shown: v.clone(),
            block: v.instance,
            name: v.name,
            why: doze_config::Differs {
                unwritten: (v.why.projects.iter())
                    .filter_map(|p| doze_projects::shared::no_file(&p.name, &p.dir))
                    .collect(),
                projects: v.why.projects.into_iter().map(|p| p.name).collect(),
                settings: v.why.settings,
                unseen: (v.why.unseen.into_iter())
                    .map(|u| doze_config::Unseen {
                        volume: u.volume,
                        name: u.name,
                        path: u.path,
                    })
                    .collect(),
            },
        }
    }
}

fn verb<'a>(n: usize, one: &'a str, many: &'a str) -> &'a str {
    if n == 1 { one } else { many }
}

impl Differs {
    /// The refusal, as every reader of it has it.
    #[must_use]
    pub fn refusal(&self) -> String {
        self.why.sentence(&self.name)
    }

    /// Both ways out that touch no other stack, for `stack`, which asks for it.
    #[must_use]
    pub fn ways_out(&self, stack: &str) -> String {
        self.why.fix(&self.name, stack)
    }
}

/// What a script writes for `action`: the runs its button makes, without what only the app reads; a script allows the
/// change whatever it is.
fn script(action: &StackAction) -> String {
    let line = |run: &Vec<String>| {
        let changes = run.iter().any(|w| w == CHANGE_AS);
        let leaves = run.iter().any(|w| w == LEAVE_AS);
        let words = (run.iter().take_while(|w| *w != CHANGE_AS && *w != LEAVE_AS))
            .filter(|w| !matches!(w.as_str(), "--json" | "-y"));
        let line = words.fold("doze".to_owned(), |line, w| format!("{line} {w}"));
        let line = line + if leaves { " --data-agreed" } else { "" };
        line + if changes { " --change-shared" } else { "" }
    };
    action
        .runs()
        .iter()
        .map(line)
        .collect::<Vec<_>>()
        .join(" && ")
}

/// Every other stack that uses one of `all`, each once.
fn others(all: &[Differs]) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for o in all.iter().flat_map(|d| &d.why.projects) {
        if !out.contains(&o.as_str()) {
            out.push(o);
        }
    }
    out
}

/// The settings that differ, by name; of which container, when there is more than one.
fn what_differs(all: &[Differs]) -> Fact {
    let mut said = Vec::new();
    for (i, d) in all.iter().enumerate() {
        if i > 0 {
            said.push(Span::plain("; "));
        }
        if all.len() > 1 {
            said.push(Span::plain(format!("{}: ", d.name)));
        }
        said.extend(bold(d.why.settings.iter().map(String::as_str)));
    }
    let n = all.iter().map(|d| d.why.settings.len()).sum();
    fact(verb(n, "differs", "differ"), said)
}

/// What the change does to them, and which data one starts without.
fn what_changes(me: &str, all: &[Differs], names: &[&str]) -> Vec<Fact> {
    let it = verb(all.len(), "it", "them");
    let made = format!(
        "{} {} made again with {me}’s settings",
        and_list(names),
        verb(all.len(), "is", "are"),
    );
    if all.iter().all(|d| d.why.unseen.is_empty()) {
        let keeps = verb(all.len(), "keeps its", "keep their");
        let said =
            format!("{made} and {keeps} volumes; what was written in {it} outside them is deleted");
        return vec![says("changes", said)];
    }
    let said = format!("{made}; what was written in {it} outside volumes is deleted");
    let without = all.iter().filter_map(|d| {
        let said = doze_config::unseen::without(&d.name, &d.why.unseen);
        (!said.is_empty()).then(|| says("but", said))
    });
    std::iter::once(says("changes", said))
        .chain(without)
        .collect()
}

/// What has come to it since `before` was shown: the projects, settings and volumes that a yes to that did not cover.
fn since(before: &[DiffersView], all: &[Differs]) -> Vec<Fact> {
    let mut out = Vec::new();
    let mut new = |said: String| out.push(says("new", said));
    for d in all {
        let name = &d.name;
        let was = before.iter().find(|b| b.name == *name).map(|b| &b.why);
        let now = &d.shown.why;
        let projects: Vec<&str> = (now.projects.iter())
            .filter(|p| !was.is_some_and(|w| w.projects.iter().any(|s| s.dir == p.dir)))
            .map(|p| p.name.as_str())
            .collect();
        if !projects.is_empty() {
            let uses = verb(projects.len(), "uses", "use");
            new(format!("{} {uses} {name} now too", and_list(&projects)));
        }
        // Of one that nobody else used before, all of it is new: the question itself says the rest.
        let Some(was) = was else { continue };
        let settings: Vec<&str> = (now.settings.iter())
            .filter(|s| !was.settings.contains(s))
            .map(String::as_str)
            .collect();
        if !settings.is_empty() {
            let differs = verb(settings.len(), "differs", "differ");
            new(format!("{} {differs} now too", and_list(&settings)));
        }
        let volume = |v: &&UnseenVolume| !was.unseen.iter().any(|s| s.volume == v.volume);
        if now.unseen.iter().any(|v| volume(&v)) {
            new(format!("{name} would lose sight of data now"));
        }
    }
    out
}

/// Before `action` brings `st` up: other stacks use what it would change. Its yes is `action` with the change allowed, as
/// far as it is shown here. An `action` that was agreed to before is asked again, for what has come since, said first.
/// `turned` are the containers whose data does not come along, said here too, so that one question says all.
#[must_use]
pub fn differs_dialog(
    st: &StackView,
    all: &[Differs],
    turned: &[Turned],
    action: &StackAction,
) -> Dialog {
    let (action, before) = match action {
        StackAction::ChangeShared(a, shown) => (&**a, shown.as_slice()),
        a => (a, &[][..]),
    };
    let (me, others) = (st.name.as_str(), others(all));
    let names: Vec<&str> = all.iter().map(|d| d.name.as_str()).collect();
    let (it, both) = (
        verb(all.len(), "it", "them"),
        match others.len() {
            1 => "both".to_owned(),
            n => format!("all {}", n + 1),
        },
    );
    let mut facts = Vec::new();
    if !before.is_empty() {
        facts.extend(since(before, all));
    }
    facts.push(what_differs(all));
    facts.extend(what_changes(me, all, &names));
    facts.push(says(
        "then",
        format!(
            "{} {} on; {} next start is refused until {} doze.hcl says the same",
            and_list(&others),
            verb(others.len(), "runs", "run"),
            verb(others.len(), "its", "each one’s"),
            verb(others.len(), "its", "that"),
        ),
    ));
    facts.extend(
        all.iter()
            .flat_map(|d| &d.why.unwritten)
            .map(|w| says("but", w.as_str())),
    );
    // One way out for all of them: the first one's, which names who has the settings.
    if let Some(d) = all.first() {
        facts.push(says(
            "or",
            format!("cancel, and {}", d.why.without_change(&d.name, me)),
        ));
    }
    if !turned.is_empty() {
        facts.extend(turned_facts(st, turned));
    }
    let shown: Vec<DiffersView> = all.iter().map(|d| d.shown.clone()).collect();
    let change = StackAction::ChangeShared(Box::new(action.clone()), shown.clone());
    let chosen = action.chosen();
    let chosen: Vec<&str> = chosen.iter().map(String::as_str).collect();
    Dialog {
        kind: "differs".into(),
        needed: !all.is_empty(),
        title: format!(
            "{} {} {} too · change {it} for {both}?",
            and_list(&others),
            verb(others.len(), "uses", "use"),
            and_list(&names),
        ),
        facts,
        shown,
        left: change.leaves().to_vec(),
        stack: true,
        buttons: vec![
            Button::run(format!("Change {it} for {both}"), &change.name(), &chosen),
            Button::cancel(),
        ],
        default: 1,
        foot: vec![format!("From a script: {}", script(&change))],
        ..Dialog::default()
    }
}
