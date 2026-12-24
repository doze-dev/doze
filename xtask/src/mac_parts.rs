//! The parts of `cargo xtask mac-check` (`mac_check.rs` runs them): what each of CI's macOS jobs was, until CI had none.
//! `.githooks/pre-push` asks for them by the planner's list (`MAC_CHECKS` in `tools/ci-plan/decide.ts`), which a test
//! below holds these to.

use std::process::Command;

/// One part: the CI job it stands in for, and the program with its arguments (`{tmp}` is a folder deleted after the run)
/// and settings.
pub(crate) struct Part {
    pub(crate) job: &'static str,
    pub(crate) program: &'static str,
    pub(crate) args: &'static [&'static str],
    pub(crate) env: &'static [(&'static str, &'static str)],
    /// How the planner's names narrow it, when it can be run for some of them.
    pub(crate) narrow: Option<Narrow>,
    /// The part whose tests it would run again over the same names, and the setting that leaves them out.
    pub(crate) repeats: Option<(&'static str, &'static str, &'static str)>,
}

/// How the planner's names narrow a part: the variable its script reads them from, what stands before each, and what is
/// set beside them.
pub(crate) struct Narrow {
    names: &'static str,
    before: &'static str,
    also: Option<(&'static str, &'static str)>,
}

impl Narrow {
    pub(crate) fn env(&self, names: &[&str]) -> Vec<(&'static str, String)> {
        let list: Vec<String> = names
            .iter()
            .map(|n| format!("{}{n}", self.before))
            .collect();
        let also = self.also.map(|(name, value)| (name, value.to_owned()));
        std::iter::once((self.names, list.join(" ")))
            .chain(also)
            .collect()
    }
}

/// A program a part drives, asked for before anything is built: no script then installs one unasked, and no test fails
/// for one half an hour in. It is run, not looked up: a version manager's shim is on `PATH` and does not run until a
/// version is chosen.
pub(crate) struct Need {
    /// The part, or `part:name`, that drives it: a run that does not get there does not need it.
    pub(crate) word: &'static str,
    pub(crate) tool: &'static str,
    /// What it is run with to see that it answers.
    args: &'static [&'static str],
    /// A variable that names the program by its path instead.
    named_by: Option<&'static str>,
    /// Who needs it, and how to get it.
    pub(crate) how: &'static str,
}

impl Need {
    pub(crate) fn answers(&self) -> bool {
        let named = self
            .named_by
            .and_then(std::env::var_os)
            .filter(|p| !p.is_empty());
        Command::new(named.unwrap_or_else(|| self.tool.into()))
            .args(self.args)
            .output()
            .is_ok_and(|o| o.status.success())
    }
}

pub(crate) const PARTS: &[Part] = &[
    // The workspace's lint and tests, the app's apart.
    Part {
        job: "macos-check",
        program: ".github/ci/check.sh",
        args: &[],
        env: &[("CI_PLATFORM_ONLY", "true")],
        narrow: Some(Narrow {
            names: "CI_CRATES",
            before: "-p ",
            also: Some(("CI_SCOPE", "crates")),
        }),
        repeats: None,
    },
    // doze-os and the module protocol: their feature builds and doze-fetch's live registry test, beside the tests
    // macos-check has just run.
    Part {
        job: "macos-os",
        program: ".github/ci/os.sh",
        args: &[],
        env: &[],
        narrow: Some(Narrow {
            names: "CI_OS_PKGS",
            before: "",
            also: None,
        }),
        repeats: Some(("macos-check", "CI_OS_PLAIN", "false")),
    },
    // The desktop app. The planner never narrows it: every step but the lint is about the one program.
    Part {
        job: "macos-app",
        program: "tools/mac-check/app.sh",
        args: &[],
        env: &[],
        narrow: None,
        repeats: None,
    },
    // Each module against the engine builds it declares.
    Part {
        job: "macos-modules",
        program: ".github/ci/modules.sh",
        args: &["aarch64-apple-darwin"],
        env: &[],
        narrow: Some(Narrow {
            names: "CI_MODULE_PARTS",
            before: "",
            also: None,
        }),
        repeats: None,
    },
];

/// ci.yml's `env:`, so that a warning fails a build here as it does there.
pub(crate) const CI_ENV: &[(&str, &str)] = &[
    ("RUSTFLAGS", "-D warnings"),
    ("CARGO_PROFILE_DEV_DEBUG", "0"),
    ("CARGO_PROFILE_TEST_DEBUG", "0"),
];

/// What the scripts are narrowed with.
pub(crate) const NARROWING: &[&str] = &[
    "CI_SCOPE",
    "CI_CRATES",
    "CI_THEMES",
    "CI_TOOLS",
    "CI_OS_PKGS",
    "CI_OS_PLAIN",
    "CI_MODULE_PARTS",
];

pub(crate) const NEEDS: &[Need] = &[Need {
    word: "macos-modules",
    tool: "gh",
    args: &["auth", "token"],
    named_by: None,
    how: "macos-modules downloads the engine builds with it: `brew install gh`, then `gh auth login`",
}];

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
        for part in PARTS.iter().filter(|p| p.program != "cargo") {
            let script = read(part.program);
            assert!(script.starts_with("#!"), "{}", part.program);
            let mac_only = part.env.contains(&("CI_PLATFORM_ONLY", "true"));
            assert_eq!(
                mac_only,
                script.contains("CI_PLATFORM_ONLY"),
                "{}",
                part.program
            );
        }
        let ci = read(".github/workflows/ci.yml");
        for (name, value) in CI_ENV {
            assert!(ci.contains(&format!("\n  {name}: {value}\n")), "{name}");
        }
    }

    /// Every `CI_` setting a script reads is one a part sets or `run_part` clears, so the caller's own narrows nothing; and
    /// what a part is narrowed with is something its script reads.
    #[test]
    fn a_script_is_narrowed_by_its_part_alone() {
        for part in PARTS {
            let script = read(part.program);
            for word in script.split(|c: char| !(c.is_ascii_uppercase() || c == '_')) {
                if word.starts_with("CI_") && word.len() > 3 {
                    assert!(
                        NARROWING.contains(&word) || word == "CI_PLATFORM_ONLY",
                        "{} reads {word}",
                        part.program
                    );
                }
            }
            for (name, _) in part.narrow.iter().flat_map(|n| n.env(&["a"])) {
                assert!(
                    script.contains(name),
                    "{} does not read {name}",
                    part.program
                );
            }
            if let Some((earlier, name, _)) = part.repeats {
                assert!(
                    script.contains(name),
                    "{} does not read {name}",
                    part.program
                );
                assert!(PARTS.iter().any(|p| p.job == earlier));
            }
        }
    }

    #[test]
    fn check_is_narrowed_to_crates_as_cis_plan_narrowed_it() {
        let check = PARTS.iter().find(|p| p.job == "macos-check").unwrap();
        assert_eq!(
            check.narrow.as_ref().unwrap().env(&["a", "b"]),
            [
                ("CI_CRATES", "-p a -p b".to_owned()),
                ("CI_SCOPE", "crates".to_owned())
            ]
        );
    }

    #[test]
    fn a_need_is_met_by_a_program_that_runs() {
        let need = |tool| Need {
            word: "macos-check",
            tool,
            args: &["--version"],
            named_by: None,
            how: "",
        };
        assert!(need("cargo").answers());
        assert!(!need("doze-no-such-program").answers());
    }
}
