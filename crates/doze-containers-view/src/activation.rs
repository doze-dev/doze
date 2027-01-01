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

/// What follows once the virtual machine has ended, for what ran in it. Its next start is the first container's, and no
/// restart policy brings that about; the containers of doze's projects are doze's to wake.
#[must_use]
pub fn start_again(inv: &Invocation) -> String {
    format!(
        "{} for each container that ran, also one with --restart always (doze starts those of its projects itself, when \
         they are used)",
        inv.cmd("start NAME")
    )
}

/// The way to another engine while containers run, `install` being the command that brings it. The virtual machine ends
/// first: it is the old engine's, and the new one would take it over as it is.
fn change_now(install: &str, inv: &Invocation) -> String {
    format!(
        "{}, then {}, then {}",
        inv.cmd("sleep --force"),
        inv.cmd(install),
        start_again(inv)
    )
}

fn shell(inv: &Invocation) -> String {
    format!("eval \"$({})\"", inv.cmd("shell-init"))
}

/// The first `dzc` on a Mac set the engine up by itself (no init step): said once, above what
/// was asked.
#[must_use]
pub fn set_up() -> crate::text::Line {
    crate::text::Line::new()
        .span(doze_display::Tone::Good, "✓")
        .text("  set up for you · the engine starts when something connects and leaves when idle")
}

/// The first `dzc` could not set the engine up: why, and the command that does it by hand.
#[must_use]
pub fn not_set_up(why: &str, inv: &Invocation) -> String {
    format!(
        "note: the containers engine could not be set up: {why}\n  fix: {}",
        inv.cmd("install")
    )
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
        "the containers engine {engine} is ready: {them}, so the engine in use stays until none is; {} then switches. \
         To switch now: {}",
        inv.cmd("install"),
        change_now("install", inv)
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
    .fix(change_now("install --previous", inv))
}

/// An engine started by hand answers on the socket the job would hold. Asleep it would go on answering there, so here it is
/// stopped, which ends its virtual machine too.
#[must_use]
pub fn started_by_hand(socket: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_MACHINE,
        format!("an engine started by hand answers at {socket}: two engines cannot share one home"),
    )
    .note("the launchd job starts the engine itself from now on")
    .fix(format!(
        "{}, then {}, then {}",
        inv.cmd("engine stop"),
        inv.cmd("install"),
        start_again(inv)
    ))
}

/// The folder of the engine's copies, `at`, is a link to `to`, where `its` are the engine's: none is deleted there. The way on
/// moves those alone, for there may be more.
#[must_use]
pub fn copies_behind_a_link(at: &str, to: &str, its: &[String]) -> Problem {
    let quote = |s: &str| format!("'{}'", s.replace('\'', r"'\''"));
    let place = quote(at);
    let its: Vec<String> = its.iter().map(|p| quote(p)).collect();
    let fix = match its.is_empty() {
        true => format!("rm {place}"),
        false => format!(
            "rm {place} && mkdir {place} && mv {} {place}",
            its.join(" ")
        ),
    };
    Problem::new(
        codes::ENGINE_MACHINE,
        format!("{at} is a link to {to}, and nothing is deleted through a link: the engine stays"),
    )
    .fix(fix)
}

/// Nothing of the engine is installed for this home.
#[must_use]
pub fn not_installed() -> Problem {
    Problem::new(
        codes::NOTHING_TO_DO,
        "the containers engine is not installed for this Doze home (no launchd job, no engine copy)",
    )
}

/// The engine was uninstalled on purpose (on the day `on`): what every command that needs it says, with the one fix.
/// Nothing sets it up again by itself meanwhile, so the fix is the person's.
#[must_use]
pub fn uninstalled(on: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::ENGINE_DOWN,
        format!("the engine is uninstalled (you removed it on {on})"),
    )
    .note("nothing sets it up again by itself: not Doze at its start, not dzc, not a stack's container")
    .fix(inv.cmd("install"))
}

/// `uninstall` again, with the engine already uninstalled on purpose (on the day `on`): nothing to do.
#[must_use]
pub fn already_uninstalled(on: &str, inv: &Invocation) -> Problem {
    Problem::new(
        codes::NOTHING_TO_DO,
        format!("the containers engine is already uninstalled (you removed it on {on})"),
    )
    .note(format!("{} puts it back", inv.cmd("install")))
}

/// `uninstall` done on a Mac.
#[must_use]
pub fn removed(
    kept: &crate::install::Kept,
    deleted: bool,
    others: &[String],
    inv: &Invocation,
) -> String {
    let data = &kept.data;
    let mut said = if deleted && let Some(still) = kept.still_there() {
        format!("removed the containers engine; {still}")
    } else if deleted {
        format!("removed the containers engine and its data ({data})")
    } else {
        format!(
            "removed the containers engine; its data stays in {data} ({} removes it)",
            inv.cmd("uninstall --delete-data")
        )
    };
    if !others.is_empty() {
        said.push_str(&format!(
            "; it stays uninstalled for {} too, until {}",
            others.join(" and "),
            inv.cmd("install")
        ));
    }
    said
}

/// The engine's launchd job as `doctor` found it on a Mac.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// Loaded, its file the one the copy in use wants.
    Installed {
        /// The engine it runs, in a few words.
        engine: String,
    },
    /// Installed, with a newer copy waiting for no container to run.
    Waiting {
        /// The engine it runs.
        engine: String,
        /// The one that waits.
        waiting: String,
    },
    /// No job for this Doze home.
    Missing,
    /// The job's file is there (or launchd holds it) but the two do not agree, or its engine copy is gone.
    Stale,
}

/// `doctor`'s row for the launchd job.
#[must_use]
pub fn doctor_row(job: &Job, inv: &Invocation) -> crate::doctor::Check {
    use crate::doctor::{Check, State};
    match job {
        Job::Installed { engine } => Check::new(
            "launchd job",
            State::Ok,
            format!("engine {engine}, started on the first connection"),
        ),
        Job::Waiting { engine, waiting } => Check::new(
            "launchd job",
            State::Warn,
            format!("engine {engine}; {waiting} waits until no container runs"),
        )
        .more(format!("to switch now: {}", change_now("install", inv)))
        .fix(change_now("install", inv)),
        Job::Missing => Check::new(
            "launchd job",
            State::Warn,
            "not installed for this Doze home: nothing starts the engine",
        )
        .fix(inv.cmd("install")),
        Job::Stale => Check::new(
            "launchd job",
            State::Warn,
            "out of date: its file, launchd and the engine copy do not agree",
        )
        .fix(inv.cmd("install")),
    }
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
                Some(
                    format!(
                        "{}, then {}, then {}",
                        inv.cmd("engine stop"),
                        inv.cmd("install"),
                        start_again(&inv)
                    )
                    .as_str()
                )
            );
        }
        assert!(no_set(&Invocation::dzc()).message.contains("this dzc"));
    }

    /// To stop the engine alone left people with the old virtual machine, and with containers that did not run.
    #[test]
    fn an_update_ends_the_machine_first_and_starts_what_ran_last() {
        let dzc = Invocation::dzc();
        let way = "dzc sleep --force, then dzc install, then dzc start NAME for each container that ran, also one with \
                   --restart always (doze starts those of its projects itself, when they are used)";
        assert!(pending("0.4.0", 2, &dzc).ends_with(&format!("To switch now: {way}")));
        assert_eq!(
            busy(1, &dzc).fix,
            Some(way.replace("dzc install", "dzc install --previous"))
        );
        let doze = pending("0.4.0", 2, &Invocation::doze());
        assert!(
            doze.ends_with(&way.replace("dzc", "doze containers")),
            "{doze}"
        );
    }

    #[test]
    fn what_stays_says_why() {
        assert!(
            kept(Kept::NewerThere, "0.3.0", "0.4.0").contains("never replaced by an older one")
        );
        assert!(
            kept(Kept::DirtyOverClean, "0.4.0 (dev)", "0.3.0").contains("never replaces a release")
        );
        let kept = crate::install::Kept {
            data: "/d".into(),
            ..Default::default()
        };
        let both = removed(&kept, false, &["Doze".to_owned()], &Invocation::dzc());
        assert!(
            both.contains("dzc uninstall --delete-data")
                && both.contains("it stays uninstalled for Doze too, until dzc install"),
            "{both}"
        );
    }
}

#[cfg(test)]
mod doctor_tests {
    use super::*;
    use crate::doctor::State;

    #[test]
    fn the_job_row_says_what_starts_the_engine_and_the_fix() {
        let inv = Invocation::dzc();
        let ok = doctor_row(
            &Job::Installed {
                engine: "0.1.0 (abc)".into(),
            },
            &inv,
        );
        assert_eq!((ok.state, ok.fix), (State::Ok, None));
        let waiting = doctor_row(
            &Job::Waiting {
                engine: "0.1.0".into(),
                waiting: "0.2.0".into(),
            },
            &inv,
        );
        assert_eq!(waiting.state, State::Warn);
        let way = waiting.fix.unwrap();
        assert!(
            way.starts_with("dzc sleep --force, then dzc install, then dzc start NAME"),
            "{way}"
        );
        // A person reads the second line; the fix alone is a document's.
        assert_eq!(waiting.more, Some(format!("to switch now: {way}")));
        for job in [Job::Missing, Job::Stale] {
            let row = doctor_row(&job, &Invocation::doze());
            // A warning: the engine row fails on its own when nothing answers.
            assert_eq!(row.state, State::Warn);
            assert_eq!(row.fix.as_deref(), Some("doze containers install"));
        }
    }
}
