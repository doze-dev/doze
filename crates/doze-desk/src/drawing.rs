//! The thread that draws the window also moves the menu bar and runs the stop at power-off, so it reads no file, waits
//! for no socket and runs no program: one slow disk would freeze them all.
//!
//! Two things keep it so. In the app's crate and this one, clippy refuses the calls that do such work (`clippy.toml`),
//! and each place that is on another thread says so. And the app marks its drawing thread, so that in a debug build,
//! which the tests and the captures are, the functions here that work on files panic when that thread calls them.

use std::cell::Cell;

thread_local! {
    static DRAWS: Cell<bool> = const { Cell::new(false) };
}

/// This thread draws from now on.
pub fn mark() {
    DRAWS.with(|d| d.set(true));
}

/// This thread does not draw any more (a test's thread runs the next test).
pub fn unmark() {
    DRAWS.with(|d| d.set(false));
}

/// Whether this thread draws.
#[must_use]
pub fn here() -> bool {
    DRAWS.with(Cell::get)
}

/// In a debug build, panics when this thread draws: `what` may wait for a disk, a socket or a program.
#[track_caller]
pub fn not_here(what: &str) {
    debug_assert!(!here(), "{what} on the thread that draws");
}

#[cfg(test)]
mod tests {
    /// Clippy reads the nearest `clippy.toml` alone: the two crates' are one list, and hold what the workspace's says.
    #[test]
    fn the_lints_of_the_crates_that_draw_are_the_workspaces_and_more() {
        let here = include_str!("../clippy.toml");
        assert_eq!(here, include_str!("../../../apps/doze-app/clippy.toml"));
        let all = include_str!("../../../clippy.toml").lines();
        for l in all.filter(|l| l.contains(" = ")) {
            assert!(here.lines().any(|h| h == l), "missing: {l}");
        }
    }

    #[test]
    #[should_panic(expected = "a file is read on the thread that draws")]
    fn the_thread_that_draws_reads_no_file() {
        super::not_here("a file is read");
        super::mark();
        super::not_here("a file is read");
    }
}
