//! fixd: doze's repair helper on macOS, for the few machine repairs that need root and are always safe to make, so
//! doze can make them without asking for a password each time (owner decision 2026-11-28).
//!
//! The network daemon gives up root once its interface is up, and is never made root again. fixd is a second launchd
//! job, `dev.doze.fixd`: the same root-owned copy of the program netd runs, started with [`ARG`], socket-activated
//! (launchd holds [`SOCKET`] and starts fixd on the first connection), with no `KeepAlive`. It answers requests and
//! exits after [`IDLE`] with none.
//!
//! It does three things, and nothing else ([`Verb`]):
//! - `reload`: `notify State:/Network/PrivateDNS` to `/usr/sbin/scutil` on its standard input (configd re-reads
//!   /etc/resolver), then `/usr/bin/killall -HUP mDNSResponder`, then `/usr/bin/dscacheutil -flushcache`: macOS
//!   reads /etc/resolver again and forgets answers it cached before a route existed;
//! - `zone-route`: writes /etc/resolver/doze with fixed content (this machine's zone resolver, from the job's own
//!   arguments), whole (a temporary file beside the folder, renamed in), then reloads; never over someone else's file;
//! - `kick-netd`: `/bin/launchctl kickstart system/dev.doze.netd`, which starts the network daemon when it is not
//!   running. When launchd is holding its restart back (the job's `ThrottleInterval`, 10 s, after it exited), the
//!   kickstart does not return until the throttle runs out, and launchd starts netd then by itself (`KeepAlive`).
//!   fixd waits at most [`KICK_WAIT`] for it, then answers that launchd will start netd within its throttle; the
//!   kickstart is left to finish and is reaped, never killed for being slow (seen on the owner's Mac, 2026-12-05:
//!   fixd waited the throttle out, 10 s, and the ask gave up at its 5 s).
//!
//! The gate, every request ([`decide`]): the peer's user id, from the kernel (`getpeereid`), must be the one the job was
//! installed for (setup writes it in the plist, and the socket itself is that user's, mode 0600); a request is one
//! JSON line of at most [`MAX_REQUEST`] bytes, `{"verb":"<verb>"}` and no other field: no path, no argument, nothing a
//! caller could aim. Then the verb's rate limit ([`LIMITS`]), kept in a root-owned file so an exit does not reset it.
//! Each answer, done or refused, is a line in [`LOG`]. Commands run by absolute path, with an empty environment, and no
//! shell.

use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime};

/// The argument that makes a doze program run as fixd (the launchd job's second argument).
pub const ARG: &str = "--doze-fixd";
/// The launchd job's label.
pub const LABEL: &str = "dev.doze.fixd";
/// The socket launchd listens on for fixd: in /var/run, which only root can write, so nobody else can put a socket
/// there that pretends to be fixd.
pub const SOCKET: &str = "/var/run/doze-fixd.sock";
/// The job's `Sockets` entry the socket is handed over under.
pub const SOCKET_NAME: &str = "Listener";
/// Every answer fixd gave, a line each (and its own errors).
pub const LOG: &str = "/var/log/doze-fixd.log";
/// The rate limits' memory between runs: root's, in /var/run (gone at boot, as the limits may be).
pub const STATE: &str = "/var/run/doze-fixd.state";
/// How long fixd waits for another request before it exits.
pub const IDLE: Duration = Duration::from_secs(5);
/// The longest request line, newline included.
pub const MAX_REQUEST: usize = 256;
/// The network daemon's job file, as setup installs it (setup's `Paths` and the stack daemon read this one).
pub const NETD_PLIST: &str = "/Library/LaunchDaemons/dev.doze.netd.plist";
/// The network daemon's job, the only one `kick-netd` starts.
pub const NETD_JOB: &str = "system/dev.doze.netd";
/// The longest fixd waits for `launchctl kickstart` before it answers a kick: well inside an ask's 5 s
/// ([`crate::fixd_client::TIMEOUT`]), and long past a kickstart that has nothing to wait for (milliseconds).
pub const KICK_WAIT: Duration = Duration::from_secs(1);
/// Goes into fixd's job, so a setup whose fixd differs installs it again.
///
/// 2: a version 1 job may run a copy of the desktop app that did not know [`ARG`], and restarts without end.
pub const VERSION: &str = "2";

/// What fixd can be asked to do: the whole list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Verb {
    /// Have mDNSResponder read /etc/resolver again, and flush the caches.
    Reload,
    /// Write /etc/resolver/doze (fixed content), then reload.
    ZoneRoute,
    /// Start the network daemon's job.
    KickNetd,
}

impl Verb {
    /// Every verb.
    pub const ALL: [Verb; 3] = [Verb::Reload, Verb::ZoneRoute, Verb::KickNetd];

    /// The verb as a request spells it.
    pub fn word(self) -> &'static str {
        match self {
            Verb::Reload => "reload",
            Verb::ZoneRoute => "zone-route",
            Verb::KickNetd => "kick-netd",
        }
    }

    /// The verb a request names, when it names one.
    pub fn from_word(w: &str) -> Option<Verb> {
        Verb::ALL.into_iter().find(|v| v.word() == w)
    }

    /// What it does, as a person reads it.
    pub fn says(self) -> &'static str {
        match self {
            Verb::Reload => {
                "had macOS reload its DNS settings (configd poked, mDNSResponder HUPed, the caches flushed)"
            }
            Verb::ZoneRoute => "wrote /etc/resolver/doze and had macOS reload it",
            Verb::KickNetd => "started the doze network daemon (launchctl kickstart)",
        }
    }

    /// The request line for this verb.
    pub fn request(self) -> String {
        format!("{{\"verb\":\"{}\"}}\n", self.word())
    }
}

/// How often a verb may be done: at most once per `gap`, at most `per_hour` times an hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    pub gap: Duration,
    pub per_hour: usize,
}

/// Each verb's limit. A reload is cheap, and asked for after a route is written or a name refused: once per 5 s, 60 an
/// hour. Writing the zone's route is rarer still. netd's own job restarts it at most every 10 s (its
/// `ThrottleInterval`), so a kick sooner than that would only wait the same throttle out.
pub const LIMITS: [(Verb, Limit); 3] = [
    (
        Verb::Reload,
        Limit {
            gap: Duration::from_secs(5),
            per_hour: 60,
        },
    ),
    (
        Verb::ZoneRoute,
        Limit {
            gap: Duration::from_secs(5),
            per_hour: 30,
        },
    ),
    (
        Verb::KickNetd,
        Limit {
            gap: Duration::from_secs(10),
            per_hour: 20,
        },
    ),
];

/// A verb's limit.
pub fn limit(v: Verb) -> Limit {
    LIMITS.iter().find(|(w, _)| *w == v).map_or(
        Limit {
            gap: Duration::from_secs(3600),
            per_hour: 0,
        },
        |(_, l)| *l,
    )
}

/// Why a request was not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The peer is not the user fixd was installed for (or the kernel would not say who it is).
    Peer(Option<u32>),
    /// The request line is longer than [`MAX_REQUEST`].
    TooLong,
    /// Not one JSON object with a `verb` string and nothing else.
    Malformed,
    /// A verb fixd does not have.
    UnknownVerb,
    /// Done too recently, or too often this hour: when it may be asked again.
    Rate(Duration),
    /// /etc/resolver/doze is someone else's file: never written over.
    Foreign,
    /// It was done, and failed: what failed.
    Failed(String),
}

impl Refusal {
    /// The reply's word for it.
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::Peer(_) => "peer",
            Refusal::TooLong => "too-long",
            Refusal::Malformed => "malformed",
            Refusal::UnknownVerb => "unknown-verb",
            Refusal::Rate(_) => "rate",
            Refusal::Foreign => "foreign",
            Refusal::Failed(_) => "failed",
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Peer(Some(uid)) => write!(f, "uid {uid} may not ask"),
            Refusal::Peer(None) => f.write_str("the peer's uid is not known"),
            Refusal::TooLong => write!(f, "a request is one line of at most {MAX_REQUEST} bytes"),
            Refusal::Malformed => f.write_str(r#"a request is {"verb":"<verb>"} and nothing else"#),
            Refusal::UnknownVerb => f.write_str("no such verb (reload, zone-route, kick-netd)"),
            Refusal::Rate(d) => write!(f, "done too recently; again in {} ms", d.as_millis()),
            Refusal::Foreign => {
                f.write_str("/etc/resolver/doze is someone else's file; fixd leaves it alone")
            }
            Refusal::Failed(why) => f.write_str(why),
        }
    }
}

/// The one line fixd answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    pub ok: bool,
    /// The verb asked for, when there was one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verb: Option<String>,
    /// What was done, or why not.
    pub said: String,
    /// A refusal's code ([`Refusal::code`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// For a rate refusal: when it may be asked again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_ms: Option<u64>,
}

impl Reply {
    /// The answer to a request: what was done, or why not.
    pub fn of(verb: Option<Verb>, result: &Result<String, Refusal>) -> Reply {
        match result {
            Ok(said) => Reply {
                ok: true,
                verb: verb.map(|v| v.word().to_owned()),
                said: said.clone(),
                refused: None,
                retry_ms: None,
            },
            Err(r) => Reply {
                ok: false,
                verb: verb.map(|v| v.word().to_owned()),
                said: r.to_string(),
                refused: Some(r.code().to_owned()),
                retry_ms: match r {
                    Refusal::Rate(d) => Some(u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
                    _ => None,
                },
            },
        }
    }

    /// The reply as its line.
    pub fn line(&self) -> String {
        let mut s =
            serde_json::to_string(self).unwrap_or_else(|_| r#"{"ok":false,"said":"?"}"#.into());
        s.push('\n');
        s
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    verb: String,
}

/// The verb a request line names: one JSON object, `{"verb":"<verb>"}`, nothing else, at most [`MAX_REQUEST`] bytes.
/// A trailing newline (and spaces around the object) is allowed.
pub fn parse_request(line: &[u8]) -> Result<Verb, Refusal> {
    if line.len() > MAX_REQUEST {
        return Err(Refusal::TooLong);
    }
    let text = std::str::from_utf8(line).map_err(|_| Refusal::Malformed)?;
    let text = text.strip_suffix('\n').unwrap_or(text);
    // An object and nothing else: serde would read a struct from an array too (`["reload"]`), which the table caught.
    if text.contains('\n') || !text.trim_start().starts_with('{') {
        return Err(Refusal::Malformed);
    }
    let req: Request = serde_json::from_slice(text.as_bytes()).map_err(|_| Refusal::Malformed)?;
    Verb::from_word(&req.verb).ok_or(Refusal::UnknownVerb)
}

#[path = "fixd_limit.rs"]
mod limit;
#[cfg(unix)]
pub use limit::Files;
pub use limit::{COALESCE, Coalesce, LOG_MAX, Limiter, audit_line, one_line, with_held};

/// The gate: whether a request on a connection may be done. `peer` is the kernel's word for who connected (`None`
/// when it would not say), `allowed` the user the job was installed for. Who first, then what, then how often; the
/// first that says no is the answer. Nothing here does anything.
pub fn decide(
    peer: Option<u32>,
    allowed: u32,
    line: &[u8],
    limiter: &Limiter,
    now: SystemTime,
) -> Result<Verb, Refusal> {
    if peer != Some(allowed) {
        return Err(Refusal::Peer(peer));
    }
    let verb = parse_request(line)?;
    limiter.check(verb, now).map_err(Refusal::Rate)?;
    Ok(verb)
}

#[path = "fixd_act.rs"]
mod act;
pub use act::{Existing, KICK_HELD, Machine, Waited, doze_shaped, perform, zone_route_text};

// fixd serves on macOS only; the tests run it on every Unix.
#[cfg(any(target_os = "macos", all(test, unix)))]
#[path = "fixd_run.rs"]
mod run;

/// What fixd was installed with: the user it answers, and the zone resolver's port (both from the job's arguments).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub uid: u32,
    pub port: u16,
}

impl Config {
    /// The job's arguments after [`ARG`]: `<uid> <port>`, nothing else.
    pub fn from_args(args: &[String]) -> Option<Config> {
        match args {
            [uid, port] => Some(Config {
                uid: uid.parse().ok()?,
                port: port.parse().ok().filter(|p| *p > 0)?,
            }),
            _ => None,
        }
    }
}

/// Where fixd keeps what it must remember, behind a trait so the gate's memory is tested without root's files.
pub trait Keep {
    /// The limiter's file, when there is one (empty when there is none or it cannot be read).
    fn load(&self) -> String;
    /// Writes the limiter's file; what failed, when it did.
    fn save(&self, text: &str) -> Result<(), String>;
    /// Adds a line to the log.
    fn log(&self, line: &str);
}

/// What one fixd process remembers between connections: the limits as it has seen them (a floor under the file, so
/// a file that cannot be read or saved never resets them) and the refusal lines it is holding back.
#[derive(Debug, Default)]
pub struct Memory {
    pub floor: Limiter,
    pub coalesce: Coalesce,
}

/// One connection's request, read, gated, done and answered: the reply. `peer` is the kernel's (uid, pid). The verb
/// is counted before it is done, so a verb that fails still counts against its limit. A done verb's line is always
/// written; a refusal's at most once per [`COALESCE`] per kind, with how many were held back.
pub fn handle(
    line: &[u8],
    peer: (Option<u32>, Option<i32>),
    cfg: &Config,
    (m, keep): (&dyn Machine, &dyn Keep),
    mem: &mut Memory,
    now: SystemTime,
) -> Reply {
    let mut limiter = Limiter::from_text(&keep.load(), now).merged(&mem.floor);
    let gated = decide(peer.0, cfg.uid, line, &limiter, now);
    // The verb named, for the log, even when the gate said no (never for a peer that may not ask: what it sent is
    // not read).
    let named = match &gated {
        Ok(v) => Some(*v),
        Err(Refusal::Peer(_)) => None,
        Err(_) => parse_request(line).ok(),
    };
    let result = gated.and_then(|v| {
        limiter.record(v, now);
        mem.floor.record(v, now);
        if let Err(e) = keep.save(&limiter.text()) {
            keep.log(&audit_line(
                now,
                peer,
                Some(v),
                &Err(Refusal::Failed(format!("the limits were not saved: {e}"))),
            ));
        }
        perform(v, cfg, m)
    });
    let line = audit_line(now, peer, named, &result);
    match &result {
        Ok(_) => keep.log(&line),
        Err(r) => {
            if let Some(held) = mem.coalesce.admit(r.code(), now) {
                keep.log(&with_held(&line, held));
            }
        }
    }
    Reply::of(named, &result)
}

/// What fixd says as it exits: the refusals it held back and never wrote, by kind.
pub fn farewell(mem: &mut Memory, keep: &dyn Keep, now: SystemTime) {
    for (code, n) in mem.coalesce.drain() {
        let stamp = audit_line(now, (None, None), None, &Ok(String::new()));
        let when = stamp.split(' ').next().unwrap_or_default();
        keep.log(&format!(
            "{when} {n} more refused={code} held back, not logged one by one\n"
        ));
    }
}

/// fixd itself, as launchd starts it (`<program> --doze-fixd <uid> <port>`): takes the socket launchd holds, answers
/// one request per connection, and exits after [`IDLE`] with none. Exit 0 when idle; 2 for arguments it was not
/// installed with, or a start that is not launchd's as root; what waits on the socket is closed first
/// (`server::turn_away`).
pub fn serve(args: &[String]) -> u8 {
    let Some(cfg) = Config::from_args(args) else {
        doze_os::log_line::line(format_args!(
            "doze-fixd: usage: doze {ARG} <uid> <port> (started by launchd, installed by doze dns-setup)"
        ));
        server::turn_away();
        return 2;
    };
    server::run(&cfg)
}

#[path = "fixd_server.rs"]
mod server;

#[cfg(test)]
#[path = "fixd_tests.rs"]
mod tests;
