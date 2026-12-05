//! What fixd does on the machine for each verb: the commands it runs and the one file it writes, and the check that
//! the file it would write over is doze's own for this zone.

use super::{Config, KICK_WAIT, NETD_JOB, Refusal, Verb};
use std::path::Path;
use std::time::Duration;

/// The zone route's one content: this machine's zone resolver on 127.0.0.1 at `port`.
pub fn zone_route_text(port: u16) -> String {
    format!("nameserver 127.0.0.1\nport {port}\n")
}

/// Whether a resolver file's text is doze's own for this zone (a nameserver on 127.0.0.1 and `port`, the one fixd
/// was installed with, nothing else), which `zone-route` may write again. Anything else, a doze route for another
/// port included, is someone else's: that one is `doze dns-setup`'s to change, not a repair's.
pub fn doze_shaped(text: &str, port: u16) -> bool {
    let (mut server, mut ours) = (false, false);
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match l.split_once(char::is_whitespace) {
            Some(("nameserver", "127.0.0.1")) => server = true,
            Some(("port", p)) if p.trim().parse::<u16>() == Ok(port) => ours = true,
            _ => return false,
        }
    }
    server && ours
}

/// A file as fixd finds it before writing over it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Existing {
    Absent,
    Text(String),
    /// There, and not readable as text (not UTF-8, or the read failed): never taken for absent.
    Unreadable,
}

/// How a program run with a bound on the wait ([`Machine::run_within`]) ended, as far as fixd waited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waited {
    /// It exited within the bound: done, or what failed.
    Exited(Result<(), String>),
    /// Still running at the bound: left to finish, and reaped when it does (never killed for being slow).
    Late,
}

/// What fixd does on the machine, behind a trait so the verbs are tested without it: run a program (absolute path,
/// fixed arguments, empty environment) and write a file whole.
pub trait Machine {
    /// Runs `program` with `args`; what failed, when it did.
    fn run(&self, program: &str, args: &[&str]) -> Result<(), String>;
    /// [`Machine::run`], waiting at most `bound` for it to exit: a program still running then is left to finish
    /// (and reaped), and the answer does not wait for it.
    fn run_within(&self, program: &str, args: &[&str], bound: Duration) -> Waited;
    /// [`Machine::run`] with `input` on the program's standard input (scutil reads its commands there).
    fn run_input(&self, program: &str, args: &[&str], input: &str) -> Result<(), String>;
    /// The file at `path`, as it is.
    fn read(&self, path: &Path) -> Existing;
    /// Writes `text` to `path` whole: to `tmp` first, then renamed over `path` (`path`'s folder is made first).
    fn write_whole(&self, path: &Path, tmp: &Path, text: &str) -> Result<(), String>;
}

const SCUTIL: &str = "/usr/sbin/scutil";
/// What configd is told, on scutil's standard input: a notify of a key its IPMonitor watches, which has it re-read
/// /etc/resolver (its own watch of the folder can die; `crate::trust_store`'s `POKE_CONFIGD` says how that was found).
const POKE: &str = "notify State:/Network/PrivateDNS\n";
const KILLALL: &str = "/usr/bin/killall";
const DSCACHEUTIL: &str = "/usr/bin/dscacheutil";
const LAUNCHCTL: &str = "/bin/launchctl";
const ZONE_ROUTE: &str = "/etc/resolver/doze";
const ZONE_ROUTE_TMP: &str = "/etc/.doze-resolver-doze.tmp";
/// A kick's answer when launchctl kickstart has not returned within [`KICK_WAIT`]: launchd is holding netd's restart
/// back, and starts it itself when its throttle runs out (the kickstart, left running, returns then).
pub const KICK_HELD: &str = "asked launchd to start the doze network daemon; launchd is holding its restart back (its \
                             10 s throttle) and starts it within 10 s";

/// Does `verb` on `m`.
pub fn perform(verb: Verb, cfg: &Config, m: &dyn Machine) -> Result<String, Refusal> {
    // configd first (it re-reads /etc/resolver), then mDNSResponder (it reads configd's new configuration), then the
    // caches.
    let reload = || -> Result<(), Refusal> {
        m.run_input(SCUTIL, &[], POKE).map_err(Refusal::Failed)?;
        m.run(KILLALL, &["-HUP", "mDNSResponder"])
            .map_err(Refusal::Failed)?;
        // The flush is a help, not the point: its failure is not the reload's.
        let _ = m.run(DSCACHEUTIL, &["-flushcache"]);
        Ok(())
    };
    match verb {
        Verb::Reload => reload()?,
        Verb::ZoneRoute => {
            let path = Path::new(ZONE_ROUTE);
            match m.read(path) {
                Existing::Absent => {}
                Existing::Text(t) if doze_shaped(&t, cfg.port) => {}
                Existing::Text(_) | Existing::Unreadable => return Err(Refusal::Foreign),
            }
            m.write_whole(path, Path::new(ZONE_ROUTE_TMP), &zone_route_text(cfg.port))
                .map_err(Refusal::Failed)?;
            reload()?;
        }
        // launchctl kickstart waits while launchd holds netd's restart back (its ThrottleInterval, 10 s), longer than
        // an ask waits for fixd (5 s): fixd waits at most KICK_WAIT, then answers that launchd will start it.
        Verb::KickNetd => match m.run_within(LAUNCHCTL, &["kickstart", NETD_JOB], KICK_WAIT) {
            Waited::Exited(Ok(())) => {}
            Waited::Exited(Err(e)) => return Err(Refusal::Failed(e)),
            Waited::Late => return Ok(KICK_HELD.to_owned()),
        },
    }
    Ok(verb.says().to_owned())
}
