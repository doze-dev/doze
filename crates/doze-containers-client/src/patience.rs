//! How long the engine is waited for. An engine that hangs takes a connection and a request, hangs up on nobody and says
//! nothing, for ever; one that works says hello at once, whatever it is busy with.
//!
//! | What is waited for                                  | How long                                                    |
//! |-----------------------------------------------------|-------------------------------------------------------------|
//! | the hello of an engine that runs                    | [`HELLO_WITHIN`], or what the caller says                   |
//! | the hello of one that the connection has started    | [`STARTS_WITHIN`]                                           |
//! | an answer that the engine only has to look up       | [`LOOKS_WITHIN`]                                            |
//! | what takes its own time (a stop, a start, a clean)  | no limit, while the engine greets who asks (`Watch`)        |
//! | a stream (events, logs, stats, a pull)              | no limit: it may rightly say nothing; its reader ends it    |
//!
//! So the limits are on silence: the stop of a database is never cut short, and an engine that froze in the middle of one
//! is known within a minute.

use doze_containers_proto::control::Op;
use doze_containers_proto::{ErrorCode, Fault};
use std::path::Path;
use std::time::Duration;

/// How long an engine that runs may take to say hello to one who does not say how long.
pub const HELLO_WITHIN: Duration = Duration::from_secs(5);
/// How long one may take that the system starts for this connection: it opens its data first.
pub const STARTS_WITHIN: Duration = Duration::from_secs(30);
/// How long it may take to say what it knows without waking anything.
pub const LOOKS_WITHIN: Duration = Duration::from_secs(10);

/// How an engine at work on what takes its own time is looked after: greeted, on a connection of its own, after each
/// `every` of silence. That many times in a row without a hello, and nobody waits any longer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Watch {
    pub(crate) every: Duration,
    pub(crate) within: Duration,
    pub(crate) times: u32,
}

pub(crate) const WATCH: Watch = Watch {
    every: Duration::from_secs(15),
    within: HELLO_WITHIN,
    times: 2,
};

/// How long the hello of the engine at `socket` is waited for by one who gives an engine that runs `runs`.
#[must_use]
pub fn hello_within(socket: &Path, runs: Duration) -> Duration {
    match crate::daemon_runs(socket) {
        true => runs,
        false => runs.max(STARTS_WITHIN),
    }
}

/// Whether the engine answers `op` from what it has written down: it wakes nothing for it and waits for nobody.
pub(crate) fn is_a_look(op: &Op) -> bool {
    matches!(
        op,
        Op::EngineStatus
            | Op::EngineSettings
            | Op::ImageList
            | Op::ContainerList
            | Op::ContainerInspect { .. }
            | Op::VolumeList
            | Op::DiskUsage
    )
}

/// How an engine is kept running, which decides what a person does about one that hangs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// Doze starts it when it is needed, as this person.
    AsNeeded,
    /// Linux's service, root's: systemd starts it again when it is killed.
    Service,
    /// Somebody started it by hand on Linux, as root (`sudo`) or as this person.
    ByHand { sudo: bool },
}

impl Kept {
    #[cfg(target_os = "linux")]
    fn of(pid: Option<u32>) -> Kept {
        use crate::running::lock_holder::{is_anothers, is_the_service};
        match pid {
            Some(pid) if !is_the_service(pid) => Kept::ByHand {
                sudo: is_anothers(pid),
            },
            _ => Kept::Service,
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn of(_: Option<u32>) -> Kept {
        Kept::AsNeeded
    }
}

/// An engine that runs and says nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Silent {
    /// Its process, where the system says which it is.
    pub pid: Option<u32>,
    /// Who may end it, and who starts it again.
    pub kept: Kept,
    /// How long it was waited for.
    pub waited: Duration,
}

impl Silent {
    /// The engine at `socket`, which said nothing for `waited`.
    #[must_use]
    pub fn at(socket: &Path, waited: Duration) -> Silent {
        let pid = crate::daemon_pid(socket);
        Silent {
            pid,
            kept: Kept::of(pid),
            waited,
        }
    }

    /// What a person can do about it: wait first, for a pause ends by itself, and one who waited for a moment only is told
    /// nothing else. The virtual machine is a process of its own, so the containers do not end with the
    /// engine (docs/decisions.md of doze-containers). A service is killed too, not restarted: systemd waits 90 seconds
    /// for one that hangs before it ends it.
    #[must_use]
    pub fn fix(&self) -> String {
        match self.waited < HELLO_WITHIN {
            true => "try again in a moment".to_owned(),
            false => format!("try again in a moment; if it stays so, {}", self.way_out()),
        }
    }

    fn way_out(&self) -> String {
        let (sudo, then) = match self.kept {
            Kept::AsNeeded => ("", "it starts again when it is next needed"),
            Kept::Service => ("sudo ", "systemd starts it again"),
            Kept::ByHand { sudo: true } => ("sudo ", "then start it again as you did before"),
            Kept::ByHand { sudo: false } => ("", "then start it again as you did before"),
        };
        match (self.pid, self.kept) {
            (Some(pid), _) => {
                format!("{sudo}kill -9 {pid} ends it, and not its containers; {then}")
            }
            (None, Kept::Service) => {
                "sudo systemctl restart doze-containers · it can take 90 seconds".to_owned()
            }
            (None, _) => "doze containers engine logs says what it did last".to_owned(),
        }
    }

    pub(crate) fn fault(&self) -> Fault {
        let mut f = Fault::new(ErrorCode::Host, self.to_string());
        f.hint = Some(self.fix());
        f
    }
}

impl std::fmt::Display for Silent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the containers engine runs ")?;
        if let Some(pid) = self.pid {
            write!(f, "(pid {pid}) ")?;
        }
        write!(
            f,
            "but does not answer: it said nothing for {:?}",
            self.waited
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_who_and_what_to_do() {
        let s = Silent {
            pid: Some(4254),
            kept: Kept::AsNeeded,
            waited: HELLO_WITHIN,
        };
        assert_eq!(
            s.to_string(),
            "the containers engine runs (pid 4254) but does not answer: it said nothing for 5s"
        );
        let nobody = Silent { pid: None, ..s };
        let said = nobody.to_string();
        assert!(said.starts_with("the containers engine runs but"), "{said}");
    }

    #[test]
    fn the_way_out_is_the_one_that_works_for_this_engine() {
        let fix = |pid, kept| {
            let waited = HELLO_WITHIN;
            let fix = Silent { pid, kept, waited }.fix();
            let out = fix.strip_prefix("try again in a moment; if it stays so, ");
            out.unwrap().to_owned()
        };
        let ends = "kill -9 7 ends it, and not its containers;";
        for (kept, want) in [
            (
                Kept::AsNeeded,
                format!("{ends} it starts again when it is next needed"),
            ),
            (
                Kept::Service,
                format!("sudo {ends} systemd starts it again"),
            ),
            (
                Kept::ByHand { sudo: true },
                format!("sudo {ends} then start it again as you did before"),
            ),
            (
                Kept::ByHand { sudo: false },
                format!("{ends} then start it again as you did before"),
            ),
        ] {
            assert_eq!(fix(Some(7), kept), want);
        }
        assert!(fix(None, Kept::Service).starts_with("sudo systemctl restart doze-containers "));
        assert!(!fix(None, Kept::AsNeeded).contains("systemctl"));
        let short = Silent {
            pid: Some(7),
            kept: Kept::AsNeeded,
            waited: Duration::from_secs(2),
        };
        assert_eq!(short.fix(), "try again in a moment");
    }

    /// The engine of this test is one that a person started: `systemctl` would do nothing for it.
    #[test]
    fn one_that_has_the_lock_is_named_with_its_way_out() {
        let dir = tempfile::tempdir().unwrap();
        let lock = std::fs::File::create(dir.path().join(crate::dirs::DAEMON_LOCK)).unwrap();
        lock.lock().unwrap();
        let silent = Silent::at(&dir.path().join("engine.sock"), HELLO_WITHIN);
        let me = std::process::id();
        assert_eq!(silent.pid, Some(me));
        let fix = silent.fix();
        assert!(fix.contains(&format!(" so, kill -9 {me} ends")), "{fix}");
    }

    #[test]
    fn one_that_is_started_for_the_caller_has_longer() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("engine.sock");
        let runs = Duration::from_secs(1);
        assert_eq!(hello_within(&socket, runs), STARTS_WITHIN);
        let lock = std::fs::File::create(dir.path().join(crate::dirs::DAEMON_LOCK)).unwrap();
        lock.lock().unwrap();
        assert_eq!(hello_within(&socket, runs), runs);
    }
}
