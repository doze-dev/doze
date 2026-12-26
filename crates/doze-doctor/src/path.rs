//! Whether a terminal finds `doze`, and whether what it finds is this doze (the app's own, when the app runs doctor):
//! the one answer Settings › Machine, Needs you and `doze doctor` show (one-owner machine row 9). What a terminal finds
//! is never run: another doze is "another doze", never called older or newer, since nothing asked it.

use crate::{Check, Machine, State};
use doze_names::setup::Os;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The check's name: the `path: ` prefix is the machine contract the app reads (its "the app" section).
pub const NAME: &str = "path: doze on PATH";

/// The `doze` a terminal runs: the first in `path_var`, then where a terminal's `PATH` usually also looks (the link
/// doze makes, then Homebrew's; Go `dozeOnPath`).
pub fn found(m: &Machine, path_var: Option<&OsStr>) -> Option<PathBuf> {
    let mut on: Vec<PathBuf> = path_var
        .map(|p| std::env::split_paths(p).map(|d| d.join("doze")).collect())
        .unwrap_or_default();
    on.extend([m.paths().path_link.clone(), m.paths().homebrew_doze.clone()]);
    on.into_iter().find(|p| p.is_file())
}

/// The same program, wherever links lead.
pub(crate) fn same(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// The command that links `own` where a terminal finds it (what the one repair does with `--link-path`).
pub fn link_fix(m: &Machine, own: &Path) -> String {
    format!(
        "sudo ln -sf {} {}",
        own.display(),
        m.paths().path_link.display()
    )
}

/// The check for `own` (this doze's program), given what a terminal finds first. `None` off macOS and Linux (doze is
/// not put on the `PATH` this way there), and for a program that is not an absolute path to a file (nothing to link).
pub fn check(m: &Machine, own: Option<&Path>, path_var: Option<&OsStr>) -> Option<Check> {
    let own = own.filter(|o| o.is_absolute() && o.is_file())?;
    if !matches!(m.setup.os, Os::Mac | Os::Linux) {
        return None;
    }
    let link = &m.paths().path_link;
    Some(match found(m, path_var) {
        Some(p) if same(own, &p) => {
            Check::new(NAME, State::Ok, format!("{}, this doze", crate::shown(&p)))
        }
        // The link is this doze and something else comes first (Homebrew's doze, say): the link cannot change that, so
        // no fix is offered; the line says what to change.
        Some(p) if same(own, link) => Check::new(
            NAME,
            State::Warn,
            format!(
                "a terminal runs {} first, another doze; {} is this one: remove the other, or put {} first on \
                 PATH",
                crate::shown(&p),
                crate::shown(link),
                crate::shown(link.parent().unwrap_or(link)),
            ),
        ),
        Some(p) => Check::new(
            NAME,
            State::Warn,
            format!(
                "a terminal runs {}, another doze, not this one",
                crate::shown(&p)
            ),
        )
        .action(&link_fix(m, own)),
        None => Check::new(
            NAME,
            State::Warn,
            "not on your PATH: a terminal and scripts cannot find doze",
        )
        .action(&link_fix(m, own)),
    })
}

#[cfg(test)]
#[path = "path_tests.rs"]
mod tests;
