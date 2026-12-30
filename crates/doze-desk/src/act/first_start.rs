//! What a stop cuts of a first start, in one place for every road to one: a service's verb and that of all of them, a
//! stack's action, a shared container's, and the engine's own sleep. A database that is stopped while it sets itself up is
//! asked about at its next start, so the person is told before, by name, and Enter changes nothing then.
//!
//! No road can leave it out. Whoever acts asks [`question`] last thing before anything is sent, with the names the person was
//! told ([`Dialog::cuts`]); one that is missing there is asked about then. The questions of this crate say it themselves
//! ([`tell`]), so that a second one is not needed.

use doze_control::Verb;
use doze_display::{self as words, Instance};

use super::dialog::{Button, Dialog, Fact, Span, data_kept, dialog_of, first_start_cut};
use super::stack::{Busy, StackAction};
use crate::view::StackView;

/// What is about to be done to a stack.
#[derive(Debug, Clone, Copy)]
pub enum Doing<'a> {
    /// A verb on these services; one without a name is all of them.
    Services(Verb, &'a [String]),
    Stack(&'a StackAction),
}

/// The services of `st` whose first start `doing` cuts. A shared container is not among them: no stack stops it. Nor is one
/// that a reset empties, which its question says.
#[must_use]
pub fn cuts(st: &StackView, doing: Doing<'_>) -> Vec<String> {
    let all = |of: &dyn Fn(&str) -> bool| {
        let snap = st.words();
        let its = |v: &&Instance| v.shared.is_none() && words::in_first_start(v) && of(&v.name);
        let names = snap.instances.iter().filter(its);
        names.map(|v| v.name.clone()).collect()
    };
    match doing {
        _ if !st.running => Vec::new(),
        Doing::Services(verb, targets) if stops(verb) => {
            all(&|n| targets.iter().any(|t| t.is_empty() || t == n))
        }
        Doing::Stack(a) if a.busy() != Busy::Starting => all(&|_| true),
        _ => Vec::new(),
    }
}

/// Whether what `verb` is done to is stopped by it, its data left.
fn stops(verb: Verb) -> bool {
    // A reset deletes what a first start made; the others start something, or keep it up.
    matches!(verb, Verb::Sleep | Verb::Off | Verb::Restart)
}

/// The question that `doing` still needs, when it cuts a first start that the person was not told of. `None`: go on.
#[must_use]
pub fn question(st: &StackView, doing: Doing<'_>, told: &[String]) -> Option<Dialog> {
    let cut = cuts(st, doing);
    if cut.iter().all(|n| told.contains(n)) {
        return None;
    }
    let d = match doing {
        Doing::Services(verb, [one]) => dialog_of(st, one, verb.as_str(), None),
        Doing::Services(verb, targets) => services(st, verb, targets),
        Doing::Stack(a) => match a.busy() {
            Busy::Stopping if *a == StackAction::DownNow => super::stop_now_dialog(st),
            Busy::Removing => super::forget_dialog(st),
            Busy::Restarting => super::restart_stack_dialog(st),
            Busy::Stopping | Busy::Starting => super::stop_dialog(st),
        },
    };
    Some(d).filter(|d| d.needed)
}

/// The question before `verb` on several services, or on all of them: asked only when that cuts a first start.
pub(super) fn services(st: &StackView, verb: Verb, targets: &[String]) -> Dialog {
    let whom = if targets.iter().any(String::is_empty) {
        format!("everything in {}", st.name)
    } else {
        crate::overview::and_list(&targets.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let title = match verb {
        Verb::Off => format!("Turn {whom} off?"),
        Verb::Restart => format!("Restart {whom}?"),
        _ => format!("Sleep {whom}?"),
    };
    let d = Dialog {
        kind: verb.as_str().to_owned(),
        title,
        ..Dialog::default()
    };
    asked_for(d, cuts(st, Doing::Services(verb, targets)), targets)
}

/// `d`, which nothing else needs, with a yes and a Cancel when it cuts the first start of `cut`.
pub(super) fn asked_for(mut d: Dialog, cut: Vec<String>, targets: &[String]) -> Dialog {
    if cut.is_empty() {
        return d;
    }
    if !d.needed {
        let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
        d.needed = true;
        d.rows.push(data_kept());
        d.buttons = vec![
            Button::run(d.title.trim_end_matches('?'), &d.kind, &targets),
            Button::cancel(),
        ];
    }
    told(d, cut)
}

/// `d`, saying what its buttons cut in `st`.
#[must_use]
pub fn tell(st: &StackView, d: Dialog) -> Dialog {
    let mut cut: Vec<String> = Vec::new();
    for b in d.buttons.iter().filter(|b| !b.cancel && !d.action) {
        let its = if d.stack {
            StackAction::parse(&b.verb, &b.targets).map(|a| cuts(st, Doing::Stack(&a)))
        } else {
            Verb::parse(&b.verb).map(|v| cuts(st, Doing::Services(v, &b.targets)))
        };
        cut.extend(its.unwrap_or_default());
    }
    cut.sort();
    cut.dedup();
    told(d, cut)
}

/// `d`, saying that it cuts the first start of each of `cut`. Cancel is what Enter presses then.
#[must_use]
pub(crate) fn told(mut d: Dialog, cut: Vec<String>) -> Dialog {
    if cut.is_empty() || cut.iter().all(|n| d.cuts.contains(n)) {
        return d;
    }
    let row = first_start_cut(&cut.iter().map(String::as_str).collect::<Vec<_>>());
    if d.facts.is_empty() {
        d.rows.insert(0, row);
    } else {
        let fact = Fact {
            k: "first start".into(),
            spans: vec![Span::plain(row.v)],
            tone: "text".into(),
        };
        d.facts.insert(0, fact);
    }
    for (i, b) in d.buttons.iter_mut().enumerate() {
        b.primary = b.cancel;
        if b.cancel {
            d.default = i;
        }
    }
    d.cuts = cut;
    d
}

/// Every first start under way that stopping the containers engine cuts, each as a person knows it: `shop's db`, and a shared
/// container by its own name. `owner`: doze's own daemon for those.
#[must_use]
pub fn cut_by_the_engine(stacks: &[StackView], owner: Option<&StackView>) -> Vec<String> {
    let sleep_all = Doing::Services(Verb::Sleep, &[String::new()]);
    let mut all: Vec<String> = Vec::new();
    for st in stacks {
        let its = cuts(st, sleep_all).into_iter();
        all.extend(its.map(|n| format!("{}'s {n}", st.name)));
    }
    all.extend(owner.map(|st| cuts(st, sleep_all)).unwrap_or_default());
    all
}

#[cfg(test)]
#[path = "first_start_tests.rs"]
mod tests;
