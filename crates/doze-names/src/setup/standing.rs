//! Where the installed network daemon stands against this program's: absent, older, newer, or as good as this one. The
//! one rule setup's check, its plan, doctor and the stack's daemon read, and the one that keeps an older program from
//! putting its daemon over a newer one.

use super::{By, NetdState, SetUpBy};
use std::path::{Path, PathBuf};

/// What is installed, read from the jobs and the helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Installed {
    /// The daemon job's version; 0 for a job from before it carried one.
    pub(crate) netd: u32,
    /// The repair helper job's version, when that job is there.
    pub(crate) fixd: Option<u32>,
    pub(crate) build: Build,
}

/// The installed program against this one's build of the helper code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Build {
    /// The same code.
    Same,
    /// No program there: the job has nothing to start.
    Missing,
    /// Another build, which says which.
    Other,
    /// No build id in it: from before ids, or not a program at all.
    Unknown,
}

/// The rule. `netd` and `fixd` are this program's versions; `leaves_older`: [`super::Setup::leaves_older`].
pub(crate) fn standing(
    i: Installed,
    (netd, fixd): (u32, u32),
    (by, leaves_older): (By, bool),
) -> NetdState {
    // With its program gone a newer job is no newer daemon: there is nothing to keep.
    if i.build == Build::Missing {
        return match i.netd == netd {
            true => NetdState::Current,
            false => NetdState::Old(by.older_netd()),
        };
    }
    match i.netd.cmp(&netd) {
        std::cmp::Ordering::Greater => return NetdState::Newer,
        std::cmp::Ordering::Less if leaves_older => return NetdState::Left,
        std::cmp::Ordering::Less => return NetdState::Old(by.older_netd()),
        std::cmp::Ordering::Equal => {}
    }
    if i.fixd.is_some_and(|f| f > fixd) {
        return NetdState::Newer;
    }
    match i.build {
        Build::Same | Build::Missing => NetdState::Current,
        Build::Other if !by.replaces_other_builds() => NetdState::Current,
        Build::Other | Build::Unknown => NetdState::Old(by.older_build()),
    }
}

/// The build of the program at `helper`.
pub(crate) fn build_of(helper: &Path) -> Build {
    if !helper.exists() {
        return Build::Missing;
    }
    match crate::helper_build::of_file(helper) {
        Some(id) if id == crate::helper_build::ID => Build::Same,
        Some(_) => Build::Other,
        None => Build::Unknown,
    }
}

/// What a job's text carries under `key`.
fn value_in<'a>(job: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = job.split_once(&format!("<key>{key}</key><string>"))?;
    rest.split_once("</string>").map(|(v, _)| v)
}

/// The version a job's text carries under `key`: 0 when it carries none that is a number.
pub(crate) fn version_in(job: &str, key: &str) -> u32 {
    value_in(job, key)
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0)
}

/// The job's words for who set the names up, and with which program.
pub(crate) const BY_KEY: &str = "DOZE_NAMES_BY";
pub(crate) const PROGRAM_KEY: &str = "DOZE_NAMES_PROGRAM";

/// Who a job says set the names up. One that does not say is from before it was recorded, when only doze did.
pub(crate) fn set_up_by(job: &str) -> SetUpBy {
    SetUpBy {
        by: match value_in(job, BY_KEY) {
            Some(w) if w == By::Containers.word() => By::Containers,
            _ => By::Doze,
        },
        program: value_in(job, PROGRAM_KEY).map(|p| PathBuf::from(unescaped(p))),
    }
}

/// A job's text without who set it up: two that differ in nothing else are one setup, and changing hands needs no
/// password.
pub(crate) fn by_anyone(job: &str) -> String {
    let mut out = job.to_owned();
    for key in [BY_KEY, PROGRAM_KEY] {
        if let Some(v) = value_in(&out, key) {
            out = out.replace(&format!("<key>{key}</key><string>{v}</string>"), "");
        }
    }
    out
}

/// The text a job's escapes stand for.
fn unescaped(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// The doze home the job's text says the daemon serves: the folder of the registry among its arguments.
pub(crate) fn home_in(job: &str) -> Option<PathBuf> {
    job.split("<string>")
        .skip(1)
        .filter_map(|s| s.split_once("</string>").map(|(a, _)| a))
        .map(|a| PathBuf::from(unescaped(a)))
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n == crate::registry::FILE_NAME)
        })
        .and_then(|p| p.parent().map(Path::to_path_buf))
}

#[cfg(test)]
#[path = "standing_tests.rs"]
mod tests;
