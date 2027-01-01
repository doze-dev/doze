//! Home's head: one sentence of how things stand, and a line under it. Calm: how many stacks are up and how many of
//! their services are awake, then the last wake and why. With something in Needs you: how many things, and what
//! they are.

use std::time::SystemTime;

use doze_display as words;

use super::wakes::{Wake, because, took};
use crate::attention::Attention;
use crate::library::NOT_ALL_STOPPED;
use crate::view::StackView;

/// The head.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Head {
    pub title: String,
    pub line: String,
    /// Something needs the person: the title is drawn as a call, not a calm.
    pub needs: bool,
}

fn plural(n: usize) -> &'static str {
    words::plural(n as u64)
}

/// `All quiet. 3 stacks up, 11 of 26 services awake.`
/// The shared containers, `once` awake of all, are a service each however many stacks use them.
/// A stack that does not answer has none that is known to be awake.
fn calm(stacks: &[StackView], once: (usize, usize), now: SystemTime) -> String {
    let n = stacks.len();
    let up: Vec<&StackView> = stacks.iter().filter(|s| s.running).collect();
    let (mut awake, mut all) = once;
    let mut set_up = 0;
    for st in up.iter().filter(|s| !s.daemon_lost(now)) {
        for i in st.words().instances.iter().filter(|i| i.counts()) {
            all += 1;
            // On its first start it serves nobody yet, and it does not sleep either.
            set_up += usize::from(words::sets_up(i));
            awake += usize::from(words::awake_now(i) && !words::sets_up(i));
        }
    }
    // Also when it was put aside, nothing is said to be quiet.
    let silent = up.iter().filter(|s| s.daemon_lost(now)).count();
    if silent > 0 {
        let up = format!("{} stack{} up", up.len(), plural(up.len()));
        return match silent {
            1 => format!("{up}, 1 does not answer."),
            s => format!("{up}, {s} do not answer."),
        };
    }
    if let Some(st) = stacks.iter().find(|s| s.still_runs.is_some()) {
        return format!("{} is {NOT_ALL_STOPPED}.", super::name_of(st));
    }
    match (n, up.len(), awake) {
        (0, _, _) => "All quiet.".to_owned(),
        (n, 0, _) => format!("All quiet. {n} stack{}, none up.", plural(n)),
        (_, u, 0) if set_up == 0 => format!(
            "All quiet. {u} stack{} up, everything in {} asleep.",
            plural(u),
            if u == 1 { "it" } else { "them" }
        ),
        (_, u, a) => format!(
            "All quiet. {u} stack{} up, {a} of {all} services awake.",
            plural(u)
        ),
    }
}

/// `Last wake 2m ago: catalog, in 38 ms, for a connection.`
fn last_wake(w: &Wake, now: SystemTime) -> String {
    let ago = words::ago(now.duration_since(w.at).unwrap_or_default());
    let mut s = format!("Last wake {ago} ago: {}, in {}", w.instance, took(w.took));
    if let Some(b) = because(&w.cause) {
        s.push_str(", ");
        s.push_str(&b);
    }
    s.push('.');
    s
}

/// Each part a sentence of its own, its first letter a capital: a stack's item leads with "In market," so a service's
/// name is never capitalised, and neither is doze's or a stack's.
fn sentences(parts: &[String]) -> String {
    parts
        .iter()
        .map(|p| {
            if p.starts_with("doze ") || p.ends_with(NOT_ALL_STOPPED) {
                return format!("{p}.");
            }
            let mut c = p.chars();
            let first = c.next().map(|f| f.to_uppercase().collect::<String>());
            format!("{}{}.", first.unwrap_or_default(), c.as_str())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The head, from Needs you, the stacks and the last wake kept.
#[must_use]
pub(super) fn head(
    a: &Attention,
    (stacks, once): (&[StackView], (usize, usize)),
    last: Option<&Wake>,
    now: SystemTime,
) -> Head {
    let open: Vec<&crate::attention::Item> = a.items.iter().filter(|i| !i.fixed).collect();
    if !open.is_empty() {
        let n = open.len();
        let mut said: Vec<String> = open
            .iter()
            .take(if n > 3 { 2 } else { 3 })
            .map(|i| match (i.stack.is_empty(), i.instance.is_empty()) {
                (false, false) => format!("in {}, {}", i.stack, i.title),
                _ => i.title.clone(),
            })
            .collect();
        if n > 3 {
            said.push(format!("{} more below", n - 2));
        }
        return Head {
            title: format!(
                "{n} thing{} need{} you. The rest is fine.",
                plural(n),
                if n == 1 { "s" } else { "" }
            ),
            line: sentences(&said),
            needs: true,
        };
    }
    let mut line = "Nothing needs you.".to_owned();
    if let Some(w) = last {
        line = format!("{line} {}", last_wake(w, now));
    }
    Head {
        title: calm(stacks, once, now),
        line,
        needs: false,
    }
}
