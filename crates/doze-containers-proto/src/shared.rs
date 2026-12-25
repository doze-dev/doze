//! What the containers that projects share, and their volumes, are called in the engine: `shared.pg`, `shared.pg.data`.
//!
//! No two things get one name. A shared container's own name holds no dot (`a-z`, `0-9` and `-`), so the first two dots
//! end the parts, whatever the volume is called. And no stack's container or volume is called so: those are
//! `<stack>-<block>` and `<stack>-<block>-<volume>`, and a stack's name holds no dot either, so that a `-` comes before
//! any dot there.

/// The container of the shared container `name`.
#[must_use]
pub fn container(name: &str) -> String {
    format!("shared.{name}")
}

/// Its volume `volume`.
#[must_use]
pub fn volume(name: &str, volume: &str) -> String {
    format!("shared.{name}.{volume}")
}

/// The shared container that is called `container` in the engine.
#[must_use]
pub fn name_of(container: &str) -> Option<&str> {
    container.strip_prefix("shared.")
}
