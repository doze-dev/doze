//! The environment of doze's daemon for shared containers. One project starts it, and it runs on for all of them: it gets what
//! it needs of that project's shell, by name, and nothing else. So no secret that somebody exported there lives in it.
//!
//! It asks the containers engine over a socket and downloads nothing itself, so it has no use for a proxy's variables: they
//! are the engine's.

use std::ffi::{OsStr, OsString};

/// By their whole names: who and where the person is, and what a program needs to run at all on each system.
const NAMES: [&str; 25] = [
    "HOME",
    "PATH",
    "SHELL",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "TZ",
    "LANG",
    "LANGUAGE",
    "DOZE_HOME",
    "DOZE_ZONE",
    "DOZE_UNDER_TEST",
    "DOZE_REAL_MACHINE",
    "DOZE_GUARDED_HOME",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "USERPROFILE",
    "USERNAME",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
];
/// By how they begin: the locale, where the containers engine is, and what tests set of doze's own.
const FAMILIES: [&str; 4] = ["LC_", "DOZE_CONTAINERS_", "DOZE_ZONE_", "DOZE_TEST_"];

fn needed(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    // Windows does not tell them apart by case.
    let name = match cfg!(windows) {
        true => name.to_ascii_uppercase(),
        false => name.to_owned(),
    };
    NAMES.contains(&name.as_str()) || FAMILIES.iter().any(|f| name.starts_with(f))
}

/// Of `all`, what it gets.
pub(crate) fn passed(
    all: impl Iterator<Item = (OsString, OsString)>,
) -> impl Iterator<Item = (OsString, OsString)> {
    all.filter(|(name, _)| needed(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_of_a_project_is_passed_on() {
        let has = |name: &str| {
            let one = std::iter::once((name.into(), "x".into()));
            passed(one).count() == 1
        };
        for name in [
            "HOME",
            "PATH",
            "LC_ALL",
            "DOZE_HOME",
            "DOZE_CONTAINERS_RUN",
            "DOZE_GUARDED_HOME",
        ] {
            assert!(has(name), "{name}");
        }
        for name in [
            "DATABASE_URL",
            "AWS_SECRET_ACCESS_KEY",
            "DOZE_VAR_password",
            "DOZE_VAR_",
            "DOZE_TOKEN",
            "HTTPS_PROXY",
            "SSH_AUTH_SOCK",
            "HOMEBREW_GITHUB_API_TOKEN",
        ] {
            assert!(!has(name), "{name}");
        }
    }
}
