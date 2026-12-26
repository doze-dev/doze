//! The menu's Needs you section: a header, the newest red items each with its first fix, and one line for whatever
//! else the bell holds.

use crate::attention::{Attention, Fix, FixKind, Item};

/// How many red items the menu lists.
pub const RED_SHOWN: usize = 3;

/// The section, as data. Empty when nothing is red or worth doing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Needs {
    /// "Needs you · 2", all of the red ones counted; empty when nothing is red.
    pub header: String,
    /// The red items, newest first, at most [`RED_SHOWN`].
    pub lines: Vec<NeedLine>,
    /// What is not listed: "2 more, 3 things worth doing"; empty when there is nothing else.
    pub rest: String,
}

/// One red item: its title with its stack, its detail as the first line of its submenu, and the fix the menu can
/// press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedLine {
    pub title: String,
    pub detail: String,
    pub item: Item,
    /// The first fix that is not Show; `None` when there is none (the submenu then has Show alone).
    pub fix: Option<Fix>,
}

/// The section from the list as the bell has it.
#[must_use]
pub fn needs_of(a: &Attention) -> Needs {
    let mut n = Needs::default();
    for it in a.items.iter().filter(|i| i.red && !i.fixed).take(RED_SHOWN) {
        let mut title = it.title.clone();
        if !it.stack.is_empty() {
            title = format!("{title}   ·   {}", it.stack);
        }
        n.lines.push(NeedLine {
            title,
            detail: it.detail.clone(),
            item: it.clone(),
            fix: it.fixes.iter().find(|f| f.kind != FixKind::Show).cloned(),
        });
    }
    if !n.lines.is_empty() {
        n.header = format!("Needs you · {}", a.red);
    }
    let mut rest = Vec::new();
    if a.red > n.lines.len() {
        rest.push(format!("{} more", a.red - n.lines.len()));
    }
    if a.yellow > 0 {
        let s = if a.yellow == 1 { "" } else { "s" };
        rest.push(format!("{} thing{s} worth doing", a.yellow));
    }
    n.rest = rest.join(", ");
    n
}
