//! The `doze` Docker context (`context`, `context --remove`): made only when asked, never made current, and a
//! context of that name that doze did not make is left alone.

use crate::invocation::Invocation;
use crate::problem::{Problem, codes};

/// What `context` did, or would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextDid {
    /// It already points here.
    AlreadyHere,
    /// It would be written to `file` (`--dry-run`).
    WouldAdd {
        /// The context's metadata file.
        file: String,
    },
    /// It was added.
    Added,
    /// There is none to remove.
    NoneToRemove,
    /// Its folder would be removed (`--dry-run`).
    WouldRemove {
        /// The context's folder.
        dir: String,
    },
    /// It was removed.
    Removed,
}

impl ContextDid {
    /// The word in the document's `did`.
    #[must_use]
    pub const fn word(&self) -> &'static str {
        match self {
            ContextDid::AlreadyHere | ContextDid::NoneToRemove => "none",
            ContextDid::WouldAdd { .. } => "add",
            ContextDid::Added => "added",
            ContextDid::WouldRemove { .. } => "remove",
            ContextDid::Removed => "removed",
        }
    }

    /// The line a person reads.
    #[must_use]
    pub fn said(&self, host: &str) -> String {
        match self {
            ContextDid::AlreadyHere => format!("the doze context points at this engine ({host})"),
            ContextDid::WouldAdd { file } => format!("would write {file}:"),
            ContextDid::Added => format!(
                "added the Docker context \"doze\" ({host}); your current context is unchanged: docker --context \
                 doze …, or docker context use doze"
            ),
            ContextDid::NoneToRemove => "no doze context to remove".to_owned(),
            ContextDid::WouldRemove { dir } => format!("would remove {dir}"),
            ContextDid::Removed => {
                "removed the doze context (your current context is unchanged)".to_owned()
            }
        }
    }
}

/// A context named `doze` that doze did not make: left alone.
#[must_use]
pub fn context_foreign(file: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::CONTEXT_FOREIGN,
        format!(
            "a Docker context named \"doze\" exists ({file}) and doze did not make it: it is left as it is"
        ),
    )
    .fix(format!("docker context rm doze, then {}", inv.cmd("context")))
}

/// Docker's configuration directory cannot be found.
#[must_use]
pub fn no_docker_config(inv: &Invocation) -> Problem {
    Problem::new(
        codes::HOME_UNUSABLE,
        "Docker's configuration directory cannot be found: neither DOCKER_CONFIG nor HOME is set",
    )
    .fix(format!("DOCKER_CONFIG=~/.docker {}", inv.cmd("context")))
}

/// A file that cannot be written, in the system's words.
#[must_use]
pub fn unwritable(path: &str, why: &str) -> Problem {
    Problem::new(
        codes::HOME_UNUSABLE,
        format!("{path} cannot be written: {why}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_context_says_what_it_did_and_leaves_a_foreign_one_alone() {
        assert_eq!(ContextDid::Added.word(), "added");
        assert!(
            ContextDid::Added
                .said("unix:///x")
                .starts_with("added the Docker context \"doze\" (unix:///x)")
        );
        assert_eq!(
            ContextDid::WouldRemove { dir: "/d".into() }.said(""),
            "would remove /d"
        );
        let p = context_foreign("/c/meta.json", &Invocation::dzc());
        assert_eq!(
            p.fix.as_deref(),
            Some("docker context rm doze, then dzc context")
        );
        assert_eq!(
            no_docker_config(&Invocation::doze()).fix.as_deref(),
            Some("DOCKER_CONFIG=~/.docker doze containers context")
        );
        assert_eq!(unwritable("/x", "denied").code.exit, 10);
    }
}
