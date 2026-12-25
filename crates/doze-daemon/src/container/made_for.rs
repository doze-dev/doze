//! Which block a container or a volume in the engine was made for, by its labels: the one rule, for a start, a reset, the
//! creating of a container and all that a daemon does by itself.
//!
//! Names run together (the stack `a` with the block `b-c`, and `a-b` with `c`, are both `a-b-c`), so a name says nothing.
//! The labels are written once, when the thing is made. What they say another block's is, is never this one's.
//!
//! | It says nothing | It is |
//! |-----------------|-------|
//! | a container     | nobody's of doze's: every container doze ever made says its stack. A person made it, by hand or with Docker's tools, and may have work in it ([`Want::container_elses`]) |
//! | a volume        | a person's too, and theirs to give: a block that names it uses it, and a reset leaves it |

use super::request::{BLOCK_LABEL, STACK_LABEL, Want, is_shared};
use std::collections::BTreeMap;

/// What the labels say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Made {
    /// Made for this block.
    Here,
    /// Made for this stack, by a doze that did not write the block down.
    Stack,
    /// Made for another block.
    Elses(Elses),
    /// Nothing: not made by doze.
    Unsaid,
}

/// Whose it is instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Elses {
    /// Another stack's, and which block's when the labels say it.
    Stack(String, Option<String>),
    /// Another block's of this stack.
    Block(String),
    /// A container that doze did not make. `shared`: the block that wants its name is a shared container's.
    NotDozes { shared: bool },
}

impl Want {
    /// What `labels` say of whose it is.
    pub(super) fn made(&self, labels: &BTreeMap<String, String>) -> Made {
        match (labels.get(STACK_LABEL), labels.get(BLOCK_LABEL)) {
            (None, _) => Made::Unsaid,
            (Some(s), b) if *s != self.stack => Made::Elses(Elses::Stack(s.clone(), b.cloned())),
            (_, None) => Made::Stack,
            (_, Some(b)) if *b != self.block => Made::Elses(Elses::Block(b.clone())),
            _ => Made::Here,
        }
    }

    /// Whose it is, when `labels` say that it is another block's.
    pub(super) fn elses(&self, labels: &BTreeMap<String, String>) -> Option<Elses> {
        match self.made(labels) {
            Made::Elses(who) => Some(who),
            _ => None,
        }
    }

    /// Whose the container with `labels` is, when it is not this block's.
    pub(super) fn container_elses(&self, labels: &BTreeMap<String, String>) -> Option<Elses> {
        match self.made(labels) {
            Made::Unsaid => Some(Elses::NotDozes {
                shared: is_shared(&self.stack),
            }),
            Made::Elses(who) => Some(who),
            Made::Here | Made::Stack => None,
        }
    }
}

impl Elses {
    /// Why nothing touches `what` (a container, a volume) called `name`, which has a name of this block's; and the way out.
    pub(super) fn refusal(&self, what: &str, name: &str) -> String {
        let (whose, stack) = match self {
            Elses::Stack(s, b) => (
                match b {
                    Some(b) => format!("the block {b} of the stack {s}"),
                    None => format!("the stack {s}"),
                },
                "this stack its own `stack = \"…\"`, or ",
            ),
            Elses::Block(b) => (format!("the block {b} of this stack"), ""),
            Elses::NotDozes { shared } => {
                let key = if *shared { "shared_name" } else { "name" };
                return format!(
                    "the {what} {name} has the name that this block's gets, and doze did not make it, so it stays as it is. Rename it, or remove it (`doze containers rm {name}`), or give the block another {key} in doze.hcl"
                );
            }
        };
        let volume = match what {
            "volume" => " or its volume",
            _ => "",
        };
        format!(
            "the {what} {name} was made for {whose}, whose names come out the same as this block's, and it stays as it is. Give {stack}this block{volume} another name in its doze.hcl: it then starts beside the other, empty"
        )
    }
}

#[cfg(all(test, unix))]
#[path = "made_for_tests.rs"]
mod tests;
