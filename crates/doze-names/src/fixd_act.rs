//! What fixd does on the machine for each verb: the commands it runs and the one file it writes, and the check that
//! the file it would write over is doze's own for this zone.

use super::{Config, NETD_JOB, Refusal, Verb};
use std::path::Path;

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

/// What fixd does on the machine, behind a trait so the verbs are tested without it: run a program (absolute path,
/// fixed arguments, empty environment) and write a file whole.
pub trait Machine {
    /// Runs `program` with `args`; what failed, when it did.
    fn run(&self, program: &str, args: &[&str]) -> Result<(), String>;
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
        Verb::KickNetd => m
            .run(LAUNCHCTL, &["kickstart", NETD_JOB])
            .map_err(Refusal::Failed)?,
    }
    Ok(verb.says().to_owned())
}
