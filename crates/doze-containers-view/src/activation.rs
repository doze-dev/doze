//! Installing the engine on a Mac (`install`, `install --previous`, `uninstall`): a per-user launchd job holding the
//! engine's socket, run from a versioned copy of the engine under the Doze home. One engine per machine: the newer of
//! the two front doors' sets provides it, the one before is kept, and a newer engine is switched to only when no
//! container runs. What is said about each, once, for `dzc` and `doze containers` alike.

use crate::invocation::Invocation;
use crate::problem::{Problem, codes};

/// Why the engine in use stays when a front door brings its own set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// The engine in use is newer.
    NewerThere,
    /// The same version, from another build.
    SameVersion,
    /// This program's set is a developer's build; the engine in use is a release.
    DirtyOverClean,
    /// A version that cannot be compared.
    Unknown,
}

fn shell(inv: &Invocation) -> String {
    format!("eval \"$({})\"", inv.cmd("shell-init"))
}

/// A first install: what now listens, and how docker finds it.
#[must_use]
pub fn installed(engine: &str, inv: &Invocation) -> String {
    format!(
        "installed the containers engine {engine}: launchd holds its socket and starts it on the first docker \
         command; {}",
        shell(inv)
    )
}

/// A newer engine switched to, the one before kept.
#[must_use]
pub fn switched(engine: &str, from: &str, inv: &Invocation) -> String {
    format!(
        "switched the containers engine to {engine}, from {from} (kept: {} goes back to it)",
        inv.cmd("install --previous")
    )
}

/// The engine was this set already.
#[must_use]
pub fn already(engine: &str, repaired: bool) -> String {
    if repaired {
        format!("the containers engine {engine} is installed; its launchd job was put right")
    } else {
        format!("the containers engine {engine} is installed")
    }
}

/// The engine in use stays, and why.
#[must_use]
pub fn kept(why: Kept, own: &str, in_use: &str) -> String {
    match why {
        Kept::NewerThere => format!(
            "kept the containers engine {in_use}: it is newer than this program's {own}, and an engine is never \
             replaced by an older one"
        ),
        Kept::SameVersion => {
            format!("kept the containers engine {in_use}: this program's {own} is the same version")
        }
        Kept::DirtyOverClean => format!(
            "kept the released containers engine {in_use}: this program's {own} is a developer's build, which never \
             replaces a release"
        ),
        Kept::Unknown => format!(
            "kept the containers engine {in_use}: this program's {own} has a version that cannot be compared with it"
        ),
    }
}

/// A newer engine copied in while containers run: it waits for them.
#[must_use]
pub fn pending(engine: &str, running: usize, inv: &Invocation) -> String {
    let them = if running == 1 {
        "1 container is running".to_owned()
    } else {
        format!("{running} containers are running")
    };
    format!(
        "the containers engine {engine} is ready: {them}, so the engine in use stays until none is (or until `{}`); \
         {} then switches",
        inv.cmd("stop"),
        inv.cmd("install")
    )
}

/// Went back one step.
#[must_use]
pub fn went_back(engine: &str, from: &str, inv: &Invocation) -> String {
    format!(
        "went back to the containers engine {engine}, from {from} ({} goes forward again)",
        inv.cmd("install")
    )
}

/// A job put right by a command that found it stale.
#[must_use]
pub fn repaired(engine: &str) -> String {
    format!(
        "note: the containers engine's launchd job was out of date and was put right (engine {engine})"
    )
}

/// This program carries no engine set.
#[must_use]
pub fn no_set(inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_NO_BUILD,
        format!(
            "this {} carries no containers engine: no manifest.json in libexec/doze-containers beside it, nor in \
             Doze.app",
            inv.program()
        ),
    )
    .fix("install doze-containers (Homebrew: brew install doze-dev/tap/doze-containers) or Doze.app")
}

/// A set that is not whole, or not what its manifest says.
#[must_use]
pub fn bad_set(why: &str) -> Problem {
    Problem::new(
        codes::ENGINE_CHECKSUM,
        format!("the containers engine was not installed: {why}"),
    )
}

/// `install --previous` with nothing before.
#[must_use]
pub fn no_previous() -> Problem {
    Problem::new(
        codes::NOTHING_TO_DO,
        "there is no containers engine before this one to go back to (one step back is kept after an update)",
    )
}

/// Going back while containers run.
#[must_use]
pub fn busy(running: usize, inv: &Invocation) -> Problem {
    let them = if running == 1 {
        "1 container is running".to_owned()
    } else {
        format!("{running} containers are running")
    };
    Problem::new(
        codes::CONTAINERS_RUNNING,
        format!("{them}: the engine is changed only when none is"),
    )
    .fix(format!("{}   then try again", inv.cmd("stop")))
}

/// An engine started by hand answers on the socket the job would hold.
#[must_use]
pub fn started_by_hand(socket: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_MACHINE,
        format!("an engine started by hand answers at {socket}: two engines cannot share one home"),
    )
    .note("the launchd job starts the engine itself from now on")
    .fix(format!("{}   then {}", inv.cmd("stop"), inv.cmd("install")))
}

/// Nothing of the engine is installed for this home.
#[must_use]
pub fn not_installed() -> Problem {
    Problem::new(
        codes::NOTHING_TO_DO,
        "the containers engine is not installed for this Doze home (no launchd job, no engine copy)",
    )
}

/// `uninstall` done on a Mac.
#[must_use]
pub fn removed(data: &str, deleted: bool, others: &[String], inv: &Invocation) -> String {
    let mut said = if deleted {
        format!("removed the containers engine and its data ({data})")
    } else {
        format!(
            "removed the containers engine; its data stays in {data} ({} removes it)",
            inv.cmd("uninstall --delete-data")
        )
    };
    for other in others {
        said.push_str(&format!(
            "; {other} is installed here too and sets the engine up again when it next starts"
        ));
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_names_the_command_of_its_front_door() {
        for inv in [Invocation::dzc(), Invocation::doze()] {
            assert!(installed("0.3.0", &inv).contains(&inv.cmd("shell-init")));
            assert!(switched("0.4.0", "0.3.0", &inv).contains(&inv.cmd("install --previous")));
            assert!(pending("0.4.0", 2, &inv).contains("2 containers are running"));
            assert!(pending("0.4.0", 1, &inv).contains("1 container is running"));
            assert!(went_back("0.3.0", "0.4.0", &inv).contains(&inv.cmd("install")));
            let p = started_by_hand("/s", &inv);
            assert_eq!(
                p.fix.as_deref(),
                Some(format!("{}   then {}", inv.cmd("stop"), inv.cmd("install")).as_str())
            );
        }
        assert!(no_set(&Invocation::dzc()).message.contains("this dzc"));
    }

    #[test]
    fn what_stays_says_why() {
        assert!(
            kept(Kept::NewerThere, "0.3.0", "0.4.0").contains("never replaced by an older one")
        );
        assert!(
            kept(Kept::DirtyOverClean, "0.4.0 (dev)", "0.3.0").contains("never replaces a release")
        );
        let both = removed("/d", false, &["Doze".to_owned()], &Invocation::dzc());
        assert!(
            both.contains("dzc uninstall --delete-data")
                && both.contains("Doze is installed here too")
        );
    }
}
