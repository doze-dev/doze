//! A container a doze stack owns is put to sleep and woken the stack's way: its stack's daemon is asked, as
//! `doze sleep <block>` and `doze wake <block>` ask it in the stack's folder, and never the engine behind the stack's
//! back (the daemon would not know, and would read the sleep as a crash). Every front door says it in these words:
//! the app's page, its keys and ⌘K, `doze containers sleep`, and `dzc`, which reaches no stack and says so.

use crate::invocation::Invocation;
use crate::problem::{Problem, codes};
use crate::verbs::stack_of;
use doze_containers_proto::control::{ContainerPhase, ContainerView};

/// What is asked of a stack's daemon for one of its containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackVerb {
    /// `doze sleep <block>`.
    Sleep,
    /// `doze wake <block>`.
    Wake,
}

impl StackVerb {
    /// The doze CLI's verb.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            StackVerb::Sleep => "sleep",
            StackVerb::Wake => "wake",
        }
    }
}

/// One container's sleep or wake, as its stack's daemon is asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routed {
    /// The container's name.
    pub name: String,
    /// The stack that owns it (`post`).
    pub stack: String,
    /// Its block in that stack's `doze.hcl` (`mail`).
    pub block: String,
    /// What is asked.
    pub verb: StackVerb,
}

/// A doze stack's container to be put to sleep (`verb` Sleep) or woken (Wake): what its stack's daemon is asked.
/// `None` when the engine is the one to ask: a container no stack owns (one run by hand, or by Compose), or a wake of
/// one that is not asleep (a stopped one is started by the engine, as the stack's own `doze up` would).
#[must_use]
pub fn route(c: &ContainerView, verb: StackVerb) -> Option<Routed> {
    if verb == StackVerb::Wake && c.phase != ContainerPhase::Asleep {
        return None;
    }
    let (stack, block) = stack_of(c)?;
    Some(Routed {
        name: c.name.clone(),
        stack,
        block,
        verb,
    })
}

impl Routed {
    /// The command it is in a terminal: `doze sleep mail   (in post)`.
    #[must_use]
    pub fn cmd(&self) -> String {
        format!(
            "doze {} {}   (in {})",
            self.verb.word(),
            self.block,
            self.stack
        )
    }

    /// Doze is not running the stack: nothing was asked, and nothing was done behind its back. Exit 7, the doze
    /// CLI's own "doze is not running it".
    #[must_use]
    pub fn down(&self) -> Problem {
        Problem::new(
            codes::STACK_DOWN,
            format!(
                "{} belongs to the stack {}, and doze is not running it",
                self.name, self.stack
            ),
        )
        .note(format!(
            "its {} is the stack's to do: nothing was asked of the engine behind its back",
            self.verb.word()
        ))
        .fix(format!("doze up   (in {})", self.stack))
    }

    /// The front door reaches no doze stack (`dzc` on its own): what to type instead.
    #[must_use]
    pub fn unreached(&self, inv: &Invocation) -> Problem {
        Problem::new(
            codes::ENGINE_REFUSED,
            format!(
                "{} belongs to the stack {}: its {} is the stack's to do",
                self.name,
                self.stack,
                self.verb.word()
            ),
        )
        .note(format!("{} does not reach doze's stacks", inv.program()))
        .fix(self.cmd())
    }

    /// What the app says when doze is not running the stack: the sentence and its fix on one line.
    #[must_use]
    pub fn down_said(&self) -> String {
        format!(
            "{}: nothing was sent. In {}'s folder: doze up",
            self.down().message,
            self.stack
        )
    }
}

#[cfg(test)]
#[path = "stack_tests.rs"]
mod tests;
