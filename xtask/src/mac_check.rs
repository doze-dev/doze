//! `cargo xtask mac-check` (`just mac-check`): everything CI's macOS jobs ran, on this Mac; a pass stamps the tree in
//! `<git-dir>/doze-mac-ok` (`stamp.rs`).
//!
//! CI has no macOS job for any event since 2026-12-24 (the owner's call: GitHub rarely has a Mac runner free), so this
//! is the only thing that checks a change on macOS before a release builds it. `.githooks/pre-push` asks for the stamp
//! when the planner says the change could reach macOS (`MAC_CHECKS` in `tools/ci-plan/decide.ts`; the parts below are
//! held to that list). Elsewhere this refuses to run: the stamp says a Mac checked the tree.
//!
//! It is long (a release build of the app, every engine downloaded, the tests twice) and builds with CI's settings, so
//! apart from what the gates built. It takes four jobs unless `CARGO_BUILD_JOBS` and `RUST_TEST_THREADS` say
//! otherwise; run it under `nice -n 10` on a Mac in use.

use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::Instant;

use crate::stamp;

/// One part: the CI job it stands in for, and its script with its argument and settings.
struct Part {
    job: &'static str,
    script: &'static str,
    arg: Option<&'static str>,
    env: &'static [(&'static str, &'static str)],
}

/// The four jobs, the workspace's lint and tests first.
const PARTS: &[Part] = &[
    Part {
        job: "macos-check",
        script: ".github/ci/check.sh",
        arg: None,
        env: &[("CI_PLATFORM_ONLY", "true")],
    },
    Part {
        job: "macos-os",
        script: ".github/ci/os.sh",
        arg: None,
        env: &[],
    },
    Part {
        job: "macos-app",
        script: "tools/mac-check/app.sh",
        arg: None,
        env: &[],
    },
    Part {
        job: "macos-modules",
        script: ".github/ci/modules.sh",
        arg: Some("aarch64-apple-darwin"),
        env: &[],
    },
];

/// ci.yml's `env:`, so that a warning fails a build here as it did there.
const CI_ENV: &[(&str, &str)] = &[
    ("RUSTFLAGS", "-D warnings"),
    ("CARGO_PROFILE_DEV_DEBUG", "0"),
    ("CARGO_PROFILE_TEST_DEBUG", "0"),
];

/// What CI's plan narrows the scripts with: left in the caller's environment, it would stamp a tree half checked.
const NARROWING: &[&str] = &[
    "CI_SCOPE",
    "CI_CRATES",
    "CI_THEMES",
    "CI_TOOLS",
    "CI_OS_PKGS",
    "CI_OS_PLAIN",
    "CI_MODULE_PARTS",
];

pub(crate) fn run(args: &[String]) -> ExitCode {
    if let Some(other) = args.first() {
        eprintln!("mac-check: unknown argument `{other}` (it takes none)");
        return ExitCode::from(2);
    }
    if !cfg!(target_os = "macos") {
        eprintln!("mac-check: this is not a Mac, and only a Mac can run these checks");
        return ExitCode::FAILURE;
    }
    // The modules part downloads the engine builds with gh, and it runs last: asked for now, not an hour in.
    if !Command::new("gh")
        .args(["auth", "token"])
        .output()
        .is_ok_and(|o| o.status.success())
    {
        eprintln!("mac-check: no `gh` with a login (brew install gh, then gh auth login)");
        return ExitCode::FAILURE;
    }
    let before = stamp::tree(Path::new("."));
    // What the scripts download goes here, and goes away with it.
    let tmp = std::env::temp_dir().join(format!("doze-mac-check-{}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&tmp) {
        eprintln!("mac-check: {}: {e}", tmp.display());
        return ExitCode::FAILURE;
    }
    let ok = PARTS.iter().all(|part| run_part(part, &tmp));
    let _ = std::fs::remove_dir_all(&tmp);
    if !ok {
        println!("mac-check: failed; nothing is stamped");
        return ExitCode::FAILURE;
    }
    stamp::passed(Path::new("."), &stamp::MAC, before)
}

fn run_part(part: &Part, tmp: &Path) -> bool {
    let started = Instant::now();
    let mut command = Command::new(part.script);
    command
        .args(part.arg)
        .envs(CI_ENV.iter().copied())
        .envs(part.env.iter().copied())
        .env("RUNNER_TEMP", tmp);
    for name in NARROWING {
        command.env_remove(name);
    }
    for name in ["CARGO_BUILD_JOBS", "RUST_TEST_THREADS"] {
        if std::env::var_os(name).is_none() {
            command.env(name, "4");
        }
    }
    let ok = command.status().is_ok_and(|s| s.success());
    println!(
        "mac-check {:<13} {:<5} {:>6.1}s",
        part.job,
        if ok { "ok" } else { "FAIL" },
        started.elapsed().as_secs_f32()
    );
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &str) -> String {
        std::fs::read_to_string(format!("{}/../{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    /// The hook asks for the stamp by the planner's list, so a part the planner names must be one that runs here.
    #[test]
    fn the_parts_are_the_ones_the_planner_asks_for() {
        let planner = read("tools/ci-plan/decide.ts");
        let list = planner
            .split_once("export const MAC_CHECKS = [")
            .and_then(|(_, rest)| rest.split_once(']'))
            .unwrap()
            .0;
        let mut asked: Vec<&str> = list
            .split(',')
            .map(|n| n.trim().trim_matches('"'))
            .collect();
        let mut run: Vec<&str> = PARTS.iter().map(|p| p.job).collect();
        asked.sort_unstable();
        run.sort_unstable();
        assert_eq!(asked, run);
    }

    #[test]
    fn every_script_is_there_and_builds_with_cis_settings() {
        for part in PARTS {
            assert!(read(part.script).starts_with("#!"), "{}", part.script);
        }
        let ci = read(".github/workflows/ci.yml");
        for (name, value) in CI_ENV {
            assert!(ci.contains(&format!("\n  {name}: {value}\n")), "{name}");
        }
    }

    /// Every setting a script is narrowed by is one this clears.
    #[test]
    fn nothing_in_the_callers_environment_narrows_a_part() {
        for part in PARTS {
            let set: Vec<&str> = part.env.iter().map(|(name, _)| *name).collect();
            for word in read(part.script).split(|c: char| !(c.is_ascii_uppercase() || c == '_')) {
                if word.starts_with("CI_") && word.len() > 3 {
                    assert!(
                        NARROWING.contains(&word) || word == "CI_PLATFORM_ONLY",
                        "{} reads {word}",
                        part.script
                    );
                }
            }
            assert_eq!(
                set.contains(&"CI_PLATFORM_ONLY"),
                part.script.ends_with("check.sh")
            );
        }
    }
}
