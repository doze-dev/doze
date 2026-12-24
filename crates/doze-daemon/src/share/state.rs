//! One stack's part of a shared container, as a table: what is recorded of it, what has happened, and what is to be done.
//! Nothing here runs anything or writes anything down; `parts.rs` does, and writes every step to `shares.json` before the
//! command it leads to starts, so a daemon that is stopped at any point goes on from what is written.
//!
//! "Now" is what the container holds and what the block says at this moment: which data it has ([`Now::data`]) and the
//! `setup` text ([`Now::setup`]). A part is made when it was made in this data by this text.
//!
//! |                       | join       | serve (ready)          | setup ok         | failed | reset              | remove ok |
//! |-----------------------|------------|------------------------|------------------|--------|--------------------|-----------|
//! | none                  | wanted     | nothing                | –                | –      | refused            | –         |
//! | wanted                | same       | setup                  | made, new id     | same   | removing           | –         |
//! | made, as now          | same       | nothing                | –                | same   | removing           | –         |
//! | made, another text    | same       | setup                  | made, same id    | same   | removing           | –         |
//! | made, in other data   | same       | setup                  | made, new id     | same   | removing           | –         |
//! | removing              | same       | remove, then as wanted | –                | same   | same, or to forget | wanted    |
//! | removing, to forget   | removing   | remove                 | –                | same   | removing, or same  | none      |
//!
//! "–" cannot happen: a command runs only while its part's turn is held, in the phase that started it. The id says which
//! making it was: the same one as long as the stack's data is the same data, so a project knows by it whether its
//! migrations have to run again.

use serde::{Deserialize, Serialize};

/// Where a stack's part of a shared container stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Phase {
    /// A stack asked for it, and it is not made yet.
    Wanted,
    /// Its `setup` ended well.
    Made(Made),
    /// Its data is to be deleted: `remove` has not ended well since.
    Removing(Removing),
}

/// How a part was made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Made {
    /// New each time the stack starts with none of its data.
    pub id: String,
    /// The data it was made in ([`Now::data`]).
    pub data: String,
    /// The print of the `setup` that made it ([`Now::setup`]).
    pub setup: String,
}

/// What becomes of a part once its data is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Removing {
    /// Its record goes too, and its number is free again; else it is made again.
    pub forget: bool,
}

/// What the container holds and what the block says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Now<'a> {
    /// Which data the container has: another word once its volume was deleted and made again.
    pub data: &'a str,
    /// The print of `setup`.
    pub setup: &'a str,
}

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Input<'a> {
    /// The stack asks for its part.
    Join,
    /// The container is ready, and what is due is to be done.
    Serve(Now<'a>),
    /// `setup` ended well, started when things were `now`; `id` is one nothing had before.
    SetupOk { now: Now<'a>, id: &'a str },
    /// The command that ran did not end well.
    Failed,
    /// The stack's data is to go.
    Reset(Removing),
    /// `remove` ended well.
    RemoveOk,
}

/// What is to be done next, after the new phase is written down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Do {
    Nothing,
    /// Run `setup`.
    Setup,
    /// Run `remove`, then ask again.
    Remove,
    /// There is nothing to reset.
    Refuse,
}

/// The table above. `None`: this cannot happen, and nothing changes.
#[must_use]
pub(super) fn step(phase: Option<&Phase>, input: Input<'_>) -> Option<(Option<Phase>, Do)> {
    use Phase::{Made as IsMade, Removing as IsRemoving, Wanted};
    let same = |what| Some((phase.cloned(), what));
    let to = |next, what| Some((Some(next), what));
    match (phase, input) {
        (None, Input::Join) => to(Wanted, Do::Nothing),
        // It is asked for again before it was gone: it is deleted all the same, and then made.
        (Some(IsRemoving(_)), Input::Join) => {
            to(IsRemoving(Removing { forget: false }), Do::Nothing)
        }
        (Some(_), Input::Join) | (None, Input::Serve(_)) => same(Do::Nothing),
        (Some(IsMade(made)), Input::Serve(now)) if made.is(now) => same(Do::Nothing),
        (Some(Wanted | IsMade(_)), Input::Serve(_)) => same(Do::Setup),
        (Some(IsRemoving(_)), Input::Serve(_)) => same(Do::Remove),
        (Some(Wanted), Input::SetupOk { now, id }) => to(IsMade(now.made(id)), Do::Nothing),
        (Some(IsMade(made)), Input::SetupOk { now, id }) if !made.is(now) => {
            let id = if made.data == now.data { &made.id } else { id };
            to(IsMade(now.made(id)), Do::Nothing)
        }
        (Some(_), Input::Failed) => same(Do::Nothing),
        (None, Input::Reset(_)) => same(Do::Refuse),
        (Some(_), Input::Reset(how)) => to(IsRemoving(how), Do::Remove),
        (Some(IsRemoving(Removing { forget: true })), Input::RemoveOk) => Some((None, Do::Nothing)),
        (Some(IsRemoving(_)), Input::RemoveOk) => to(Wanted, Do::Nothing),
        (None | Some(IsMade(_) | IsRemoving(_)), Input::SetupOk { .. })
        | (None, Input::Failed | Input::RemoveOk)
        | (Some(Wanted | IsMade(_)), Input::RemoveOk) => None,
    }
}

impl Made {
    /// Whether it is made as things are `now`.
    #[must_use]
    pub(super) fn is(&self, now: Now<'_>) -> bool {
        self.data == now.data && self.setup == now.setup
    }
}

impl Now<'_> {
    fn made(self, id: &str) -> Made {
        Made {
            id: id.to_owned(),
            data: self.data.to_owned(),
            setup: self.setup.to_owned(),
        }
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
