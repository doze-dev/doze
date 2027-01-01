//! Repository tasks. Run as `cargo xtask <task>`.
//!
//! - `fuzz-check`: every parser marked `// fuzz:parser <target>` has that fuzz target.
//! - `lint-size`: no `.rs` file may grow past the hard line limit (and files past
//!   the soft limit are listed, so they get split before they hurt), nor be named for its size.
//! - `lint-start`: a program is made by `doze_start::program`, which hands it none of doze's open files.
//! - `weight`: release size, package count and idle memory against `xtask/weight-limits.txt`.
//! - `themes`: converts the Go app's design tokens into the desktop app's themes (`--check` fails if they are stale).
//! - `gates`: the checks before a push, in order; a full pass stamps the tree for `.githooks/pre-push` (`stamp.rs`).
//! - `mac-check`: what only a Mac can check, which CI does not run: the parts the change needs, or `--all`. What passed is
//!   stamped beside the tree (`mac_check.rs`).
//! - `app-bundle`: Doze.app around the desktop app, signed ad hoc (or with `DOZE_SIGN_ID`).
//! - `engine-pin`: the containers engine release `packaging/containers-engine.pin` names, fetched and checked.

mod app_bundle;
mod app_containers;
mod engine_manifest;
mod engine_pin;
mod fuzz_check;
mod gates;
mod lint_size;
mod lint_start;
mod mac_check;
mod mac_parts;
mod stamp;
mod themes;
mod weight;

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("lint-size") => lint_size::run(args.collect()),
        Some("lint-start") => lint_start::run(),
        Some("fuzz-check") => fuzz_check::run(),
        Some("weight") => weight::run(&args.collect::<Vec<_>>()),
        Some("themes") => themes::run(&args.collect::<Vec<_>>()),
        Some("gates") => gates::run(&args.collect::<Vec<_>>()),
        Some("mac-check") => mac_check::run(&args.collect::<Vec<_>>()),
        Some("app-bundle") => app_bundle::run(&args.collect::<Vec<_>>()),
        Some("engine-pin") => engine_pin::run(),
        Some(other) => usage(&format!("unknown task `{other}`")),
        None => usage("no task given"),
    }
}

fn usage(problem: &str) -> ExitCode {
    eprintln!(
        "xtask: {problem}\n\ntasks:\n  \
         lint-size [--soft N] [--hard N]   file-size gate\n  \
         lint-start                        every program is made by doze_start::program\n  \
         fuzz-check                        every marked parser has a fuzz target\n  \
         weight [package ...]              binary size, packages, idle memory against the limits file\n  \
         themes [--check]                  the desktop app's look from its tokens.css (or fail if stale)
         gates [--quick] [--keep-going]    fmt, clippy, lint-size, lint-start, fuzz-check, tests
         mac-check [--all]                 what the change needs checked on a Mac (CI has no macOS job), or every part; stamps the tree
         app-bundle [--profile P] [--out DIR] [--id ID] [--name N] [--no-scheme] [--engine-pin]   Doze.app, signed
         engine-pin                        the pinned containers engine for macOS, fetched and checked"
    );
    ExitCode::from(2)
}
