//! A tripwire between tests and the real machine: a test must never raise an administrator prompt, run sudo, ask
//! macOS's trust dialog, or write the person's real doze home. Each place that does any of those calls in here first,
//! and under a test it panics, loudly and with what it was about to do, instead of doing it.
//!
//! What is under a test:
//! - a test binary, told by where it is, through any link: cargo puts every unit and integration test in
//!   `<target>/<profile>/build/<crate>/<hash>/out/` (before Rust 1.100 in `<target>/<profile>/deps/`), and nothing doze
//!   ships runs from there;
//! - a program a test started (the doze daemon, `doze-names`, the app's doze hand): it runs from `<target>/<profile>/`,
//!   not `deps/`, but under a cargo-started process it inherits cargo's `CARGO_MANIFEST_DIR`. So a program inside a
//!   cargo target folder with that variable set is under a test too, and so is `cargo run` of one (a by-hand run that
//!   means to change the machine says `DOZE_REAL_MACHINE=1`). A link to it from anywhere is the same program; the same
//!   program run from a shell, the app bundle or a copy elsewhere is not;
//! - anything with `DOZE_UNDER_TEST=1`. Every test that starts doze says so outright: the test may itself run by hand,
//!   without cargo's variables (`tools/ci-plan/guard.ts` holds them to it).
//!
//! The end-to-end runs that change the machine on purpose say so: `DOZE_REAL_MACHINE=1`, or for sudo, the
//! administrator prompt and macOS's dialog the variables their scripts already set (`DOZE_NAMES_ROOT_E2E=1`,
//! `DOZE_ADMIN_E2E=1`). Those two never open the real doze home: they run with a `DOZE_HOME` of their own, and only
//! `DOZE_REAL_MACHINE=1` lets a test write the real one.
//!
//! Why: a new root once appeared in a developer's System keychain and their ~/.doze/ca was remade while gates ran;
//! whatever did it, no test may be able to.

use std::path::{Path, PathBuf};

/// The variable a harness sets to say that what it starts is under a test.
pub const UNDER_TEST: &str = "DOZE_UNDER_TEST";

/// The variable that lets a test reach the real machine and home on purpose (end-to-end scripts only).
pub const REAL_MACHINE: &str = "DOZE_REAL_MACHINE";

/// A doze home the guard protects as it does the real one: for the guard's own tests, which prove a spawned program
/// stops before writing it without going near the real home.
pub const GUARDED_HOME: &str = "DOZE_GUARDED_HOME";

fn set(name: &str) -> bool {
    std::env::var(name).as_deref() == Ok("1")
}

/// Whether this process is under a test: a cargo test binary, a program one started, or a harness said so.
pub fn under_test() -> bool {
    if set(UNDER_TEST) {
        return true;
    }
    let cargo = std::env::var_os("CARGO_MANIFEST_DIR").is_some();
    std::env::current_exe().is_ok_and(|exe| {
        // macOS says the path it was started by, which may be a link in a folder of any name.
        let exe = canonical(&exe);
        is_test_binary(&exe) || (cargo && in_target(&exe, std::env::var_os("CARGO_TARGET_DIR")))
    })
}

/// Whether what is the person's own on this machine (the system's containers engine) is not for this process: it is under
/// a test, and not one that asked for the real machine.
pub fn kept_from_the_machine() -> bool {
    under_test() && !set(REAL_MACHINE)
}

/// A test binary's place inside a cargo target folder: `build/<crate>/<hash>/out`, or `deps`.
fn is_test_binary(exe: &Path) -> bool {
    let above = |n: usize| exe.ancestors().nth(n).and_then(Path::file_name);
    let its_own = above(1).is_some_and(|n| n == "out") && above(4).is_some_and(|n| n == "build");
    (its_own || above(1).is_some_and(|n| n == "deps"))
        && in_target(exe, std::env::var_os("CARGO_TARGET_DIR"))
}

/// Whether `exe` is inside a cargo target folder: one named `target`, `target-<something>` or `.target` (any
/// `.target…`), one cargo marked as its own (`CACHEDIR.TAG`, which cargo writes in every target folder whatever its
/// name), or `CARGO_TARGET_DIR`.
///
/// Not by `CARGO_TARGET_DIR` alone: cargo resolves a relative one against the folder it was started in, and a test
/// runs in its package's folder, so the same words name another place there (gates run with
/// `CARGO_TARGET_DIR=../.target/x` took every test for the real machine, and tests wrote their homes into the real
/// `~/.doze/homes`).
fn in_target(exe: &Path, target_dir: Option<std::ffi::OsString>) -> bool {
    let named = exe.components().any(|c| {
        c.as_os_str()
            .to_str()
            .is_some_and(|s| s == "target" || s.starts_with("target-") || s.starts_with(".target"))
    });
    named
        || exe
            .ancestors()
            .skip(1)
            .any(|a| a.join("CACHEDIR.TAG").is_file())
        || target_dir
            .filter(|d| !d.is_empty())
            .is_some_and(|d| canonical(exe).starts_with(canonical(Path::new(&d))))
}

/// Stops a test that is about to change the real machine (`what`: "sudo", "the administrator prompt", …).
///
/// # Panics
/// Under a test, unless a machine-changing end-to-end run asked for it.
#[allow(clippy::panic)] // WHY: only a test gets here, and it must stop loudly before it changes the machine
pub fn real_machine(what: &str) {
    if under_test()
        && ![REAL_MACHINE, "DOZE_NAMES_ROOT_E2E", "DOZE_ADMIN_E2E"]
            .iter()
            .any(|v| set(v))
    {
        panic!(
            "a test tried to reach the real machine ({what}); tests must hand privileged work to a recorder. \
             ({REAL_MACHINE}=1 is for the end-to-end scripts only.)"
        );
    }
}

/// The homes a test must not write: the person's real doze home (`~/.doze` of this uid, from the user database,
/// whatever `HOME` says) and [`GUARDED_HOME`]'s.
fn guarded_homes() -> Vec<PathBuf> {
    let mut homes: Vec<PathBuf> = crate::privilege::ids()
        .and_then(|(uid, _)| crate::privilege::home_of(uid))
        .map(|h| h.join(".doze"))
        .into_iter()
        .collect();
    if let Some(h) = std::env::var_os(GUARDED_HOME).filter(|h| !h.is_empty()) {
        homes.push(PathBuf::from(h));
    }
    homes
}

/// `p` with symbolic links resolved as far as it exists: the nearest ancestor that exists canonicalized, the rest put
/// back. So a linked `~/.doze`, or a path into it that is not made yet, is compared by where it really is.
fn canonical(p: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut at = p;
    loop {
        if let Ok(real) = std::fs::canonicalize(at) {
            return rest.iter().rev().fold(real, |acc, part| acc.join(part));
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                at = parent;
            }
            _ => return p.to_path_buf(),
        }
    }
}

/// The home `path` is in that this process must not write: it is under a test, and the home is the person's real one (or
/// [`GUARDED_HOME`]).
fn kept_home(path: &Path) -> Option<PathBuf> {
    if !kept_from_the_machine() {
        return None;
    }
    let path = canonical(path);
    let mut homes = guarded_homes().into_iter();
    homes.find(|h| path.starts_with(canonical(h)))
}

/// Whether `path` is in a home this process must leave alone, for what is done unasked at each start: it is left out there,
/// where [`real_home_write`] stops the test.
pub fn is_kept(path: &Path) -> bool {
    kept_home(path).is_some()
}

/// Stops a test that is about to write under the person's real doze home (`what`: "make the certificate authority").
///
/// # Panics
/// Under a test, when `path` is in the real `~/.doze` (or [`GUARDED_HOME`]), unless `DOZE_REAL_MACHINE=1`.
#[allow(clippy::panic)] // WHY: only a test gets here, and it must stop loudly before it writes the real home
pub fn real_home_write(path: &Path, what: &str) {
    if let Some(home) = kept_home(path) {
        panic!(
            "a test tried to {what} in the real doze home ({}, which is {}); give it a DOZE_HOME of its own",
            canonical(path).display(),
            home.display()
        );
    }
}

/// Stops a test that is about to write or remove a login item of the person's own: what it would start at their next login is a
/// program that is gone by then, or one of a test.
///
/// # Panics
/// Under a test, when `path` is in the folders of this uid's home (from the user database, whatever `HOME` says) that the
/// system reads at a login, unless `DOZE_REAL_MACHINE=1`.
#[allow(clippy::panic)] // WHY: only a test gets here, and it must stop loudly before it writes the person's login items
pub fn real_login_item(path: &Path) {
    if !kept_from_the_machine() {
        return;
    }
    let home = crate::privilege::ids().and_then(|(uid, _)| crate::privilege::home_of(uid));
    let theirs = home.is_some_and(|home| {
        ["Library/LaunchAgents", ".config"]
            .iter()
            .any(|d| canonical(path).starts_with(canonical(&home.join(d))))
    });
    if theirs {
        panic!(
            "a test tried to change a login item of the person's own ({}); give it a folder of its own",
            path.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_binary_is_told_by_its_folder() {
        // This very binary, as a debugger starts it: without a word from cargo.
        const CHILD: &str = "DOZE_GUARD_TEST_CHILD";
        if std::env::var_os(CHILD).is_some() {
            assert!(under_test(), "by its place: {:?}", std::env::current_exe());
            return;
        }
        let by_hand = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "guard::tests::a_test_binary_is_told_by_its_folder",
            ])
            .env(CHILD, "1")
            .env_remove(UNDER_TEST)
            .env_remove("CARGO_MANIFEST_DIR")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&by_hand.stdout);
        assert!(
            by_hand.status.success() && said.contains("1 passed"),
            "{said}"
        );
        assert!(is_test_binary(Path::new(
            "/x/target/debug/build/doze-cli/0123abcd/out/doze_cli-0123"
        )));
        assert!(!is_test_binary(Path::new(
            "/x/build/doze-cli/0123abcd/out/doze"
        )));
        assert!(is_test_binary(Path::new(
            "/x/target/debug/deps/doze_cli-0123"
        )));
        assert!(is_test_binary(Path::new(
            "/x/target-aws/debug/deps/doze_cli-0123"
        )));
        assert!(!is_test_binary(Path::new("/x/target/debug/doze")));
        assert!(!is_test_binary(Path::new("/usr/local/bin/doze")));
        assert!(!is_test_binary(Path::new("/opt/deps/doze")));
        // A program a test started: in a target folder (named, or CARGO_TARGET_DIR), not in deps.
        assert!(in_target(Path::new("/x/target/debug/doze"), None));
        assert!(in_target(
            Path::new("/scratch/build/debug/doze"),
            Some("/scratch/build".into())
        ));
        assert!(!in_target(
            Path::new("/Applications/Doze.app/Contents/MacOS/doze"),
            None
        ));
        assert!(!in_target(
            Path::new("/usr/local/bin/doze"),
            Some("".into())
        ));
    }

    /// A target folder of any name is one: `.target/<name>` (a relative `CARGO_TARGET_DIR`, which the test's own folder
    /// cannot resolve), or any folder cargo tagged. Before 2026-12-09 both read as "not a test".
    #[test]
    fn a_target_folder_of_any_name_is_one() {
        let exe = Path::new("/w/.target/machine-page/debug/deps/doze_daemon-0123");
        assert!(is_test_binary(exe) || in_target(exe, Some("../.target/machine-page".into())));
        assert!(in_target(exe, Some("../.target/machine-page".into())));
        let base = std::env::temp_dir().join(format!("doze-guard-tag-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("builds/debug/deps")).unwrap();
        std::fs::write(
            base.join("builds/CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55",
        )
        .unwrap();
        assert!(in_target(&base.join("builds/debug/deps/x-1"), None));
        assert!(in_target(&base.join("builds/debug/doze"), None));
        assert!(!in_target(&base.join("elsewhere/doze"), None));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_test_cannot_reach_the_real_machine_or_home() {
        if set(REAL_MACHINE) {
            return;
        }
        if !["DOZE_NAMES_ROOT_E2E", "DOZE_ADMIN_E2E"]
            .iter()
            .any(|v| set(v))
        {
            assert!(std::panic::catch_unwind(|| real_machine("sudo")).is_err());
        }
        for home in guarded_homes() {
            assert!(
                std::panic::catch_unwind(|| real_home_write(&home.join("ca"), "make the CA"))
                    .is_err()
            );
        }
        real_home_write(&std::env::temp_dir().join("elsewhere"), "write elsewhere");
    }

    /// A linked doze home is compared by where it really is, and so is a path in it not made yet.
    #[cfg(unix)]
    #[test]
    fn a_link_does_not_get_past_the_guard() {
        let base = std::env::temp_dir().join(format!("doze-guard-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("real")).unwrap();
        std::os::unix::fs::symlink(base.join("real"), base.join("link")).unwrap();
        let real = canonical(&base.join("real"));
        assert_eq!(
            canonical(&base.join("link").join("ca").join("x")),
            real.join("ca").join("x")
        );
        assert!(canonical(&base.join("link/ca")).starts_with(canonical(&base.join("real"))));
        let _ = std::fs::remove_dir_all(&base);
    }
}
