//! `cargo xtask mac-check` (`just app-lint`): the desktop app, linted and tested as CI's `macos-app` job does it, and on
//! macOS a pass stamps the tree in `<git-dir>/doze-mac-ok` (`stamp.rs`).
//!
//! Since 2026-12-11 (the owner's call) pull requests and the merge queue do not run the macOS jobs: GitHub's free macOS
//! runners kept them waiting or cancelled them, and development happens on a Mac (`MACOS_ON_PRS` in
//! `tools/ci-plan/decide.ts`). `.githooks/pre-push` asks for this stamp instead, when the planner says the change would
//! have run a macOS job. The nightly run and the releases still run all four on macOS. Elsewhere the steps run but
//! stamp nothing: the stamp says a Mac checked the tree.

use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Instant;

use crate::stamp;

/// `just app-lint`'s commands, as ci.yml's `macos-app` job runs them.
const STEPS: &[&[&str]] = &[
    &[
        "clippy",
        "-p",
        "doze-app",
        "--all-targets",
        "--features",
        "capture",
        "--",
        "-D",
        "warnings",
    ],
    &[
        "clippy",
        "-p",
        "doze-app",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ],
    &[
        "clippy",
        "-p",
        "doze-os",
        "--features",
        "ui",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ],
    &["test", "-p", "doze-app", "--features", "capture"],
];

pub(crate) fn run(args: &[String]) -> ExitCode {
    if let Some(other) = args.first() {
        eprintln!("mac-check: unknown argument `{other}` (it takes none)");
        return ExitCode::from(2);
    }
    let mac = cfg!(target_os = "macos");
    let before = mac.then(|| stamp::tree(Path::new("."))).flatten();
    for step in STEPS {
        let started = Instant::now();
        let ok = Command::new("cargo")
            .args(*step)
            .status()
            .is_ok_and(|s| s.success());
        println!(
            "mac-check cargo {} {} {:.1}s",
            step.join(" "),
            if ok { "ok" } else { "FAIL" },
            started.elapsed().as_secs_f32()
        );
        if !ok {
            println!("mac-check: failed; nothing is stamped");
            return ExitCode::FAILURE;
        }
    }
    if !mac {
        println!(
            "mac-check: passed, but not on macOS: nothing is stamped (the stamp says a Mac checked the tree)"
        );
        return ExitCode::SUCCESS;
    }
    stamp::passed(Path::new("."), &stamp::MAC, before)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The steps are ci.yml's `macos-app` lint and test lines, word for word: a local pass vouches for what CI skips.
    #[test]
    fn the_steps_are_the_macos_app_jobs_lint_and_test() {
        let ci = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../.github/workflows/ci.yml"
        ))
        .unwrap();
        for step in STEPS {
            let line = format!("      - run: cargo {}\n", step.join(" "));
            assert!(ci.contains(&line), "ci.yml's macos-app has no `{line}`");
        }
    }
}
