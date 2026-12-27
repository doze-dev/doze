//! The built `doze` as a test starts it: with a home of its own, and told that it is under a test, however the test was
//! started (by cargo, a debugger or by hand) and wherever the program is linked. Every test takes it from here
//! (`tools/ci-plan/guard.ts` refuses one that names the program itself): a program without these reads and changes the
//! person's own `~/.doze`.
#![allow(dead_code, clippy::unwrap_used)] // WHY: each test uses a part of it, and a test may stop on a failure

use std::path::{Path, PathBuf};
use std::process::Command;

/// The program itself, for a script or a terminal that sets [`OWN`] too.
pub(crate) const BUILT: &str = env!("CARGO_BIN_EXE_doze");

/// What each start is given, for the doze home `home`.
pub(crate) fn own(home: &Path) -> [(&'static str, PathBuf); 4] {
    [
        (doze_os::guard::UNDER_TEST, "1".into()),
        ("HOME", home.to_path_buf()),
        ("USERPROFILE", home.to_path_buf()),
        (doze_os::home::HOME_ENV, home.to_path_buf()),
    ]
}

/// The built `doze` for the doze home `home`.
pub(crate) fn doze(home: &Path) -> Command {
    let mut cmd = Command::new(BUILT);
    cmd.envs(own(home));
    cmd
}

/// The built `doze` as a program to start as it is (a daemon's `exe`, a `doze` on the PATH): a script in `dir` that gives
/// it `home` and becomes it. On Windows the program itself, for a script has another pid there.
pub(crate) fn wrapped(dir: &Path, home: &Path) -> PathBuf {
    if cfg!(windows) {
        return BUILT.into();
    }
    let script = dir.join("doze-under-test");
    let exports: String = own(home)
        .iter()
        .map(|(name, value)| format!("export {name}='{}'\n", value.display()))
        .collect();
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        &script,
        format!("#!/bin/sh\n{exports}exec '{BUILT}' \"$@\"\n"),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let runs = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&script, runs).unwrap();
    }
    script
}
