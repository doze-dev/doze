//! A container a doze stack owns is put to sleep, woken, turned off and turned on the stack's way: its stack's daemon
//! is asked, as `doze sleep <block>`, `doze wake <block>`, `doze off <block>` and `doze on <block>` ask it in the
//! stack's folder, and never the engine behind the stack's back (the daemon would not know, and would read a sleep or
//! a stop as a crash: one with a published port it starts again at the next connection, one without it marks failed).
//! Every front door says it in these words: the app's page, its keys and ⌘K, `doze containers sleep`, `stop` and
//! `start`, and `dzc`, which reaches no stack and says so.

use crate::invocation::Invocation;
use crate::page::{Page, Verb};
use crate::problem::{Problem, codes};
use crate::verbs::stack_of;
use doze_containers_proto::control::{ContainerPhase, ContainerView};
use doze_display::Look;

/// What is asked of a stack's daemon for one of its containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackVerb {
    /// `doze sleep <block>`.
    Sleep,
    /// `doze wake <block>`.
    Wake,
    /// `doze off <block>`: out of this run; nothing wakes it until it is turned on.
    Off,
    /// `doze on <block>`: back in this run.
    On,
}

impl StackVerb {
    /// The doze CLI's verb.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            StackVerb::Sleep => "sleep",
            StackVerb::Wake => "wake",
            StackVerb::Off => "off",
            StackVerb::On => "on",
        }
    }

    /// What it is the stack's to do: `its sleep`, `turning it off`.
    const fn task(self) -> &'static str {
        match self {
            StackVerb::Sleep => "its sleep",
            StackVerb::Wake => "its wake",
            StackVerb::Off => "turning it off",
            StackVerb::On => "turning it on",
        }
    }
}

/// One container's sleep, wake, off or on, as its stack's daemon is asked for it.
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

/// A doze stack's container to be put to sleep, woken, turned off or turned on: what its stack's daemon is asked.
/// `None` when the engine is the one to ask: a container no stack owns (one run by hand, or by Compose), or a wake of
/// one that is not asleep. Off and on are the stack's whatever the container's state.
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

/// A doze stack's container's buttons, from what its page would offer one of the person's own (`own`): Turn off where
/// Stop would be, Turn on where Start would be, and only Turn on (and Remove…) once its stack has turned it off (`off`:
/// the stack's daemon says so; the engine keeps it asleep and cannot tell). Another's are `own`, as they were.
#[must_use]
pub fn page_verbs(c: &ContainerView, off: bool, own: Vec<Verb>) -> Vec<Verb> {
    if stack_of(c).is_none() {
        return own;
    }
    if off {
        return vec![Verb::TurnOn, Verb::Remove];
    }
    own.into_iter()
        .map(|v| match v {
            Verb::Stop => Verb::TurnOff,
            Verb::Start => Verb::TurnOn,
            v => v,
        })
        .collect()
}

/// A page said as off: its stack turned it off, and only turning it on brings it back.
pub fn turned_off(p: &mut Page, c: &ContainerView) {
    let Some((stack, block)) = stack_of(c) else {
        return;
    };
    p.mark = crate::text::Mark {
        glyph: Look::Off.glyph(),
        tone: Look::Off.tone(),
    };
    "off".clone_into(&mut p.state);
    "Off".clone_into(&mut p.card);
    p.sentence = format!(
        "Its stack {stack} turned it off: nothing wakes it until it is turned on, here or with doze on {block}."
    );
    // Its sleep rule is the block's, and applies once it is on again: said so, not as if it ran now.
    for f in p
        .sleep
        .iter_mut()
        .filter(|f| f.k == "Sleeps" && f.v.starts_with("after"))
    {
        f.v = format!("once on, {}", f.v);
    }
    // Its address is held, but a connection does not wake it.
    for f in p.reach.iter_mut().filter(|f| f.k == "Address") {
        f.note = f
            .note
            .split(" · ")
            .filter(|n| !n.starts_with("held while asleep"))
            .collect::<Vec<_>>()
            .join(" · ");
    }
}

impl Routed {
    /// The command it is in a terminal: `doze sleep mail   (in post)`.
    #[must_use]
    pub fn cmd(&self) -> String {
        if self.stack == crate::shared::STACK {
            return format!("doze containers {} {}", self.verb.word(), self.block);
        }
        format!(
            "doze {} {}   (in {})",
            self.verb.word(),
            self.block,
            self.stack
        )
    }

    /// What is said once the stack's daemon has done it: `its stack post turned post-mail off, as `doze off mail` does
    /// in its folder`.
    #[must_use]
    pub fn done(&self) -> String {
        let (stack, name) = (&self.stack, &self.name);
        let did = match self.verb {
            StackVerb::Sleep => format!("put {name} to sleep"),
            StackVerb::Wake => format!("woke {name}"),
            StackVerb::Off => format!("turned {name} off"),
            StackVerb::On => format!("turned {name} on"),
        };
        format!(
            "its stack {stack} {did}, as `doze {} {}` does in its folder",
            self.verb.word(),
            self.block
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
            "{} is the stack's to do: nothing was asked of the engine behind its back",
            self.verb.task()
        ))
        .fix(format!("doze up   (in {})", self.stack))
    }

    /// The front door reaches no doze stack (`dzc` on its own): what to type instead.
    #[must_use]
    pub fn unreached(&self, inv: &Invocation) -> Problem {
        Problem::new(
            codes::ENGINE_REFUSED,
            format!(
                "{} belongs to the stack {}: {} is the stack's to do",
                self.name,
                self.stack,
                self.verb.task()
            ),
        )
        .note(format!("{} does not reach doze's stacks", inv.program()))
        .fix(self.cmd())
    }

    /// Looked at again once its stack's daemon said it was done (`now`, as the engine has it then): why it is not,
    /// when a sleep or an off left it awake. `None` when it is as asked, and for a wake or an on.
    ///
    /// `older`: the daemon is from before doze followed the containers engine (its view of the block carries no engine
    /// phase). Such a daemon keeps its own awake or asleep, so a container woken in the engine behind it (a
    /// connection to its published port, an exec) stays asleep to it and its sleep does nothing: only a daemon from
    /// this doze sees it, so the fix is to bring the stack down and up. A daemon that follows the engine checks its
    /// own sleep there and says so itself; if the engine still runs it after that, it refused, and that is said.
    #[must_use]
    pub fn not_done(&self, now: &ContainerView, older: bool) -> Option<Problem> {
        let awake = matches!(
            now.phase,
            ContainerPhase::Running | ContainerPhase::Waking | ContainerPhase::Dozing
        );
        let did = match self.verb {
            StackVerb::Sleep if awake => format!("put {} to sleep", self.name),
            StackVerb::Off if awake => format!("turned {} off", self.name),
            _ => return None,
        };
        let p = Problem::new(
            codes::STACK_NOT_DONE,
            format!("{} is still awake", self.name),
        );
        Some(if older {
            p.note(self.older_said())
                .fix(format!("doze down && doze up   (in {})", self.stack))
        } else {
            p.note(format!(
                "its stack {} said it {did}, but the containers engine still runs it",
                self.stack
            ))
        })
    }

    /// `post's daemon is from an older doze and didn't see this container wake`.
    fn older_said(&self) -> String {
        format!(
            "{}'s daemon is from an older doze and didn't see this container wake",
            self.stack
        )
    }

    /// [`Routed::not_done`] as the app says it, whole, in one sentence a toast shows: what is wrong and what to do.
    #[must_use]
    pub fn not_done_said(&self, now: &ContainerView, older: bool) -> Option<String> {
        let p = self.not_done(now, older)?;
        let why = p.notes.first().cloned().unwrap_or_default();
        Some(if older {
            format!("{}: {why}: bring {} down and up", p.message, self.stack)
        } else {
            format!("{}: {why}", p.message)
        })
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
