//! Version skew: a stack's daemon, or a test's stand-in CLI, that is older than the doze asking. A daemon started
//! before (by an older doze, the Go one included, or by this program's file before it was replaced in place) keeps
//! running its own code; the one answer to it is to restart the stack, which brings it back up on this doze.
//!
//! The daemon's doze is what it said in its hello ([`crate::Connection::daemon`]): compiled into it, so it is
//! the code running, never the file on disk. The app's stack page and `doze status` both call [`daemon_skew`] on that
//! one field. A stand-in CLI (`DOZE_APP_CLI`) is asked `doze --json version` ([`ask`]): it is a program, not a daemon.

use std::path::Path;
use std::time::Duration;

use crate::{Build, InstanceView};
use serde::Deserialize;

use doze_module_proto::version::{beta, older, without_beta};

/// Whose doze is older.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum Whose {
    /// The stack's daemon.
    Daemon,
    /// The one that runs the containers projects share.
    Shared,
    /// The stand-in `doze` a test or check script named (`DOZE_APP_CLI`) in place of the app's own.
    Cli,
}

/// An older doze, as the stack page's banner and `doze status` say it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Skew {
    pub whose: Whose,
    /// Its version as it said it, or `None` when it could not say.
    pub version: Option<String>,
    /// The banner's line.
    pub text: String,
    /// What it means, and the fix.
    pub detail: String,
}

/// What restarting the stack is, in a terminal.
pub const RESTART: &str = "doze down && doze up";

/// Reads `doze --json version`'s envelope (`{"schema":"doze/v1","ok":true,"data":{…}}`), or `None` when it is not one.
pub fn read(stdout: &str) -> Option<Build> {
    // `commit` is `null` for a build that named none.
    #[derive(Deserialize)]
    struct Data {
        #[serde(default)]
        version: String,
        #[serde(default)]
        protocol: u16,
        #[serde(default)]
        commit: Option<String>,
    }
    #[derive(Deserialize)]
    struct Envelope {
        ok: bool,
        data: Option<Data>,
    }
    let e: Envelope = serde_json::from_slice(stdout.trim().as_bytes()).ok()?;
    let d = e.data.filter(|_| e.ok)?;
    (!d.version.is_empty()).then(|| Build {
        version: d.version,
        protocol: d.protocol,
        commit: d.commit.unwrap_or_default(),
    })
}

/// How long a doze may take to say its version: it reads nothing for it, but a program just installed may be checked by
/// the system the first time it runs.
const LIMIT: Duration = Duration::from_secs(30);

/// What `program --json version` says, run with nothing of the app's environment that would change it; `None` too when
/// it does not say within 30 s.
pub fn ask(program: &Path) -> Option<Build> {
    ask_within(program, LIMIT)
}

fn ask_within(program: &Path, limit: Duration) -> Option<Build> {
    let mut cmd = doze_os::start::program(program);
    cmd.args(["--json", "version"]).env_remove("DOZE_APP_CHILD");
    let said = doze_os::answer::within(&mut cmd, limit)
        .ok()
        .filter(|s| s.ok)?;
    read(&String::from_utf8_lossy(&said.out))
}

/// `other` is older than `own`: it could not say what it is (no answer, or an empty version), speaks an older module
/// protocol, or is an older release. Two development builds are not told apart (a dev build has no release number).
pub fn is_older(other: Option<&Build>, own: &Build) -> bool {
    match other.filter(|o| !o.version.is_empty()) {
        None => true,
        // A doze that names no protocol predates the field.
        Some(o) => {
            (own.protocol != 0 && o.protocol < own.protocol) || older(&o.version, &own.version)
        }
    }
}

/// Whether `own` is to take the place of a running `other`: it is newer, in one order for both, so that of two dozes at
/// most one ever replaces the other.
pub fn replaces(own: &Build, other: &Build) -> bool {
    is_older(Some(other), own) && !is_older(Some(own), other)
}

/// `own` as it tells `other`, which it [`replaces`], who asks it to end. The dozes before the first beta take `0.4.0-beta.1` for
/// no release, and refuse it; they stay as they are. So one that is no beta is told the number alone. That is still
/// newer than `other`, for a beta replaces no final release of its own number.
#[must_use]
pub fn asks_as(own: &Build, other: &Build) -> Build {
    let version = match beta(&other.version) {
        true => &own.version,
        false => without_beta(&own.version),
    };
    Build {
        version: version.to_owned(),
        ..own.clone()
    }
}

/// The verdict on the daemon of the shared containers, the process `pid`, from what it said in its hello. No project's
/// restart ends that one. `runs`: what it runs; while the first start of one is not finished nobody is told how to end it, for that
/// would cut it.
#[must_use]
pub fn shared_skew(
    said: Option<&Build>,
    own: &Build,
    (pid, runs): (Option<u32>, &[InstanceView]),
) -> Option<Skew> {
    if !is_older(said, own) {
        return None;
    }
    let version = said
        .filter(|o| !o.version.is_empty())
        .map(|o| o.version.clone());
    let which = version
        .as_ref()
        .map_or_else(|| "an older doze".to_owned(), |v| format!("doze {v}"));
    let who = pid.map(|pid| format!(" (pid {pid})")).unwrap_or_default();
    let ours = &own.version;
    let waits = first_starts(runs);
    let now = pid.filter(|_| waits.is_none());
    let now = now.map_or_else(String::new, |pid| {
        format!(
            ". kill {pid} ends it now, and puts its containers to sleep: the next doze up wakes them on doze {ours}"
        )
    });
    Some(Skew {
        whose: Whose::Shared,
        version,
        text: format!(
            "doze's daemon for shared containers{who} runs {which}, older than this doze's {ours}"
        ),
        detail: format!(
            "It makes room for doze {ours} when a project starts while nobody is connected to a shared container{}{now}",
            waits.unwrap_or_default()
        ),
    })
}

/// What else it waits for before it makes room: the first starts among `runs` that are not finished. `None`: for none.
fn first_starts(runs: &[InstanceView]) -> Option<String> {
    // A daemon that does not say it yet has one in its first start on its way, too.
    let is = |v: &&InstanceView| !v.first_start.is_empty() || v.state == "booting";
    let (seen, at_work): (Vec<_>, Vec<_>) = runs
        .iter()
        .filter(is)
        .partition(|v| v.first_start == "unfinished");
    let names = |all: &[&InstanceView]| {
        let all: Vec<&str> = all.iter().map(|v| v.name.as_str()).collect();
        all.join(" and ")
    };
    let mut out = String::new();
    if !at_work.is_empty() {
        out = format!(
            " and the first start of {} is over (a stop before that would cut it)",
            names(&at_work)
        );
    }
    if !seen.is_empty() {
        let its = names(&seen);
        out.push_str(&format!(
            ". It stays for {its}, whose first start doze has not seen finish: if `doze logs` shows that it is over, `doze up --as-is` with the block that names {its}, in a project that uses it, says so"
        ));
    }
    (!out.is_empty()).then_some(out)
}

/// The verdict on a stack's daemon, from what it said in its hello (`None` or an empty version: a daemon that
/// predates saying it). `mine` names this side in the words ("the app's", "this doze's").
pub fn daemon_skew(said: Option<&Build>, own: &Build, mine: &str) -> Option<Skew> {
    if !is_older(said, own) {
        return None;
    }
    let version = said
        .filter(|o| !o.version.is_empty())
        .map(|o| o.version.clone());
    let ours = &own.version;
    let text = match &version {
        Some(v) => format!("This stack's daemon runs doze {v}, older than {mine} {ours}"),
        None => format!("This stack's daemon runs an older doze than {mine} {ours}"),
    };
    Some(Skew {
        whose: Whose::Daemon,
        version,
        text,
        detail: format!(
            "It was started before doze was updated, and keeps running its own code. Restart the stack ({RESTART}) to run it on doze {ours}; data stays."
        ),
    })
}

/// The verdict on the stand-in `doze` at `program` (`DOZE_APP_CLI`), from what it said (`None`: it could not say).
pub fn cli_skew(program: &Path, said: Option<&Build>, own: &Build) -> Option<Skew> {
    if !is_older(said, own) {
        return None;
    }
    let shown = program.display();
    let mine = &own.version;
    let version = said.map(|o| o.version.clone());
    let text = match &version {
        Some(v) => format!("The app runs doze {v} at {shown}, older than its own {mine}"),
        None => format!("The app runs an older doze at {shown} than its own {mine}"),
    };
    Some(Skew {
        whose: Whose::Cli,
        version,
        text,
        detail: "It runs in place of the doze the app carries (DOZE_APP_CLI names it). Unset DOZE_APP_CLI and open the app again."
            .to_owned(),
    })
}

/// `a` and `b` are the same program (one may be a link to the other).
pub fn same_program(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

#[cfg(test)]
#[path = "skew_tests.rs"]
mod tests;
