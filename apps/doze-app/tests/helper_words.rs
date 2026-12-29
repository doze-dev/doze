//! The app as launchd's helper. The jobs setup installs run a root-owned copy of whichever doze program installed them,
//! and that is this app when a person set the machine up from it: each word launchd (or doze itself) starts a program
//! with must reach its code here as it does in the `doze` binary.
//!
//! The app once took `--doze-fixd` for an unknown flag of its own and exited 2 without answering the connection launchd
//! had started it for, so launchd started it again every second, for days (seen 2026-12-24, on a Mac whose launchd had
//! crashed the day before; the loop is the likely cause, not a proven one).
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![cfg(unix)]
#![allow(clippy::unwrap_used)] // WHY: test setup

use std::process::Command;

/// What the built app says on its standard error for `args`, and its exit code.
fn app(args: &[&str]) -> (String, Option<i32>) {
    let out = Command::new(env!("CARGO_BIN_EXE_doze-app"))
        .args(args)
        .env("DOZE_UNDER_TEST", "1")
        .env("HOME", std::env::temp_dir())
        .env("DOZE_HOME", std::env::temp_dir().join("dz-helper-words"))
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code(),
    )
}

/// Started as the repair helper without the job's two arguments, it is the helper that answers, with its own usage.
#[test]
fn the_app_started_as_the_repair_helper_is_the_repair_helper() {
    let (said, code) = app(&["--doze-fixd"]);
    assert!(said.contains("doze-fixd: usage:"), "{said}");
    assert!(!said.contains("unknown flag"), "{said}");
    assert_eq!(code, Some(2), "{said}");
}
