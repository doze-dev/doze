//! Where the installed network daemon stands against this program's: absent, older, newer, or as good as this one. The
//! one rule setup's check, its plan, doctor and the stack's daemon read, and the one that keeps an older program from
//! putting its daemon over a newer one.

use super::{By, NetdState};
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

/// The rule. `netd` and `fixd` are this program's versions.
pub(crate) fn standing(i: Installed, (netd, fixd): (u32, u32), by: By) -> NetdState {
    // With its program gone a newer job is no newer daemon: there is nothing to keep.
    if i.build == Build::Missing {
        return match i.netd == netd {
            true => NetdState::Current,
            false => NetdState::Old(by.older_netd()),
        };
    }
    match i.netd.cmp(&netd) {
        std::cmp::Ordering::Greater => return NetdState::Newer,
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

/// The version a job's text carries under `key`: 0 when it carries none that is a number.
pub(crate) fn version_in(job: &str, key: &str) -> u32 {
    job.split_once(&format!("<key>{key}</key><string>"))
        .and_then(|(_, rest)| rest.split_once("</string>"))
        .and_then(|(v, _)| v.trim().parse().ok())
        .unwrap_or(0)
}

/// The doze home the job's text says the daemon serves: the folder of the registry among its arguments.
pub(crate) fn home_in(job: &str) -> Option<PathBuf> {
    job.split("<string>")
        .skip(1)
        .filter_map(|s| s.split_once("</string>").map(|(a, _)| a))
        .map(|a| {
            PathBuf::from(
                a.replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&amp;", "&"),
            )
        })
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n == crate::registry::FILE_NAME)
        })
        .and_then(|p| p.parent().map(Path::to_path_buf))
}

#[cfg(test)]
#[path = "standing_tests.rs"]
mod tests;
