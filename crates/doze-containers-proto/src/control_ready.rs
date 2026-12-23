//! When a running container is ready: the program in it answers, as opposed to its process merely running. The
//! engine owns the fact. It probes from inside the VM (never through a published port's listener on the host, which
//! accepts before the program does), only while a container starts, and says the outcome in
//! [`crate::control::ContainerView::ready`]; a client waits for it with `container.ready` and never probes itself.
//!
//! What is probed is the container's own to say, in two labels ([`crate::labels::READY`],
//! [`crate::labels::READY_WITHIN`]) written here once ([`ReadyProbe::label`], [`ReadyProbe::parse`]) so that the
//! side that writes them and the side that reads them cannot drift.

use serde::{Deserialize, Serialize};

/// How a container is judged ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadyProbe {
    /// Every TCP port it publishes listens inside it (on an address its published port reaches, not its loopback
    /// alone). With no published TCP port: once it runs. What a container that names no probe gets, unless its
    /// image has a health check and a doze stack owns it ([`ReadyProbe::Health`]).
    Port,
    /// Its health check's command (the image's `HEALTHCHECK`, or the one it was created with) exits 0, run as the
    /// readiness probe: at once and with the probe's own back-off, not at the health check's interval.
    Health,
    /// A command run inside it exits 0.
    Exec(Vec<String>),
    /// `GET path` on one of its ports answers 2xx or 3xx, asked from inside the VM.
    Http {
        /// The container's port; `None`: the lowest TCP port it publishes.
        port: Option<u16>,
        /// The path, beginning with `/`.
        path: String,
    },
    /// Its output of this run has the text.
    Log(String),
}

impl ReadyProbe {
    /// The value of [`crate::labels::READY`] that says this probe.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Port => "port".to_owned(),
            Self::Health => "health".to_owned(),
            Self::Exec(argv) => format!(
                "exec:{}",
                serde_json::to_string(argv).unwrap_or_else(|_| "[]".to_owned())
            ),
            Self::Http {
                port: Some(port),
                path,
            } => format!("http:{port}{path}"),
            Self::Http { port: None, path } => format!("http:{path}"),
            Self::Log(text) => format!("log:{text}"),
        }
    }

    /// Reads a label's value: `port` (or `tcp`), `health`, `exec:["pg_isready","-U","app"]` (a JSON list: the
    /// program and its arguments) or `exec:pg_isready -U app` (anything else: run by the container's `/bin/sh -c`),
    /// `http:/healthz` or `http:8080/healthz`, `log:ready to accept connections`.
    ///
    /// # Errors
    /// What is wrong with the value, in a sentence that names the forms.
    pub fn parse(label: &str) -> Result<Self, String> {
        let forms = "port, health, exec:COMMAND, http:[PORT]/PATH or log:TEXT";
        let (kind, arg) = label.split_once(':').unwrap_or((label, ""));
        match (kind.trim(), arg) {
            ("port" | "tcp", "") => Ok(Self::Port),
            ("health", "") => Ok(Self::Health),
            ("exec", command) if !command.trim().is_empty() => Ok(Self::Exec(argv_of(command)?)),
            ("http", target) => {
                let at = target.find('/').ok_or_else(|| {
                    format!("ready probe {label:?}: http needs a path that begins with /")
                })?;
                let (port, path) = target.split_at(at);
                let port = match port {
                    "" => None,
                    digits => Some(digits.parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(
                        || format!("ready probe {label:?}: {digits:?} is not a port"),
                    )?),
                };
                Ok(Self::Http {
                    port,
                    path: path.to_owned(),
                })
            }
            ("log", text) if !text.is_empty() => Ok(Self::Log(text.to_owned())),
            _ => Err(format!("ready probe {label:?}: want {forms}")),
        }
    }

    /// The probe in a few words, as a view and a log line say it (`port`, `health check`, `exec pg_isready -U app`,
    /// `http /healthz`, `log "ready"`). A port probe's ports are the engine's to add: only it knows them.
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Self::Port => "port".to_owned(),
            Self::Health => "health check".to_owned(),
            Self::Exec(argv) => format!("exec {}", argv.join(" ")),
            Self::Http {
                port: Some(port),
                path,
            } => format!("http :{port}{path}"),
            Self::Http { port: None, path } => format!("http {path}"),
            Self::Log(text) => format!("log {text:?}"),
        }
    }
}

/// An `exec:` label's command: a JSON list of strings as it is, anything else for the container's shell.
fn argv_of(command: &str) -> Result<Vec<String>, String> {
    if !command.trim_start().starts_with('[') {
        return Ok(vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            command.to_owned(),
        ]);
    }
    let argv: Vec<String> = serde_json::from_str(command)
        .map_err(|e| format!("ready probe exec:{command}: not a JSON list of strings ({e})"))?;
    if argv.first().is_none_or(String::is_empty) {
        return Err(format!("ready probe exec:{command}: no program"));
    }
    Ok(argv)
}

/// The longest a container may be given to become ready, whatever its label says: an hour.
pub const READY_WITHIN_MOST_MS: u64 = 60 * 60 * 1000;

/// Reads [`crate::labels::READY_WITHIN`]: whole milliseconds (`90000`) or seconds with the unit (`90s`), above
/// zero and at most [`READY_WITHIN_MOST_MS`].
///
/// # Errors
/// What is wrong with the value.
pub fn parse_ready_within(label: &str) -> Result<u64, String> {
    let text = label.trim();
    let ms = match text.strip_suffix("ms") {
        Some(ms) => ms.trim().parse::<u64>().ok(),
        None => match text.strip_suffix('s') {
            Some(secs) => secs
                .trim()
                .parse::<u64>()
                .ok()
                .map(|s| s.saturating_mul(1000)),
            None => text.parse::<u64>().ok(),
        },
    };
    match ms {
        Some(ms) if ms > 0 && ms <= READY_WITHIN_MOST_MS => Ok(ms),
        _ => Err(format!(
            "ready within {label:?}: want milliseconds (90000) or seconds (90s), at most an hour"
        )),
    }
}

/// Where a running container is on the way to ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReadyState {
    /// Its process runs and its probe has not passed yet; the engine is probing. A connection to one of its
    /// published ports is held until that port listens, and until its probe passes when it names one.
    Starting,
    /// Its probe passed: connections are carried at once.
    Ready,
    /// Its probe did not pass within its bound. Nothing probes it any more; it still runs, and a connection is
    /// tried once and closed if nothing takes it. [`ReadyView::why`] says what was missing.
    NotReady,
}

/// A running container's readiness, as the engine holds it for this run. Absent from a view while the container
/// does not run (created, exited, asleep, waking), and from an engine that does not say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadyView {
    /// Where it is.
    pub state: ReadyState,
    /// What is probed, in a few words: `port 5432`, `exec pg_isready -U app`, `health check`, `http /healthz`,
    /// `log "ready"`; `running` when nothing is (no published TCP port and no probe named).
    pub probe: String,
    /// How long it is given from its process's start, in milliseconds.
    pub within_ms: u64,
    /// Once ready: how long that took from its process's start, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub took_ms: Option<u64>,
    /// While not ready after its bound: why, in a sentence (`not ready within 60 s: port 5432 does not
    /// listen`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}
