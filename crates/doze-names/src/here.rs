//! Whether `.doze` names work on this machine for one doze home: one answer, in two steps, for everyone who asks.
//!
//! 1. [`Lead`]: whether the machine was set up to send this home's names to it. A stack asks before it starts, to have
//!    names or 127.0.0.1 (docs/port/names/default.md): no name is claimed yet, so only what stands here is looked at:
//!    `DOZE_ZONE`, the system's route, and whose registry the network daemon's job serves.
//!    [`crate::settle::system_leads_here`] asks for a name that is claimed.
//! 2. [`Here`]: given that, whether what serves the names is up, and whether they need a port. Every surface that shows
//!    an address asks it (`dzc`'s lists and cards, the live view, the app): a name nobody can reach is never shown,
//!    `localhost:PORT` is.
//!
//! Both are the facts setup's check is made of, so doctor, a stack and a list cannot disagree. No name is looked up and no
//! connection made, so no container and no engine is woken by looking.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// What `DOZE_ZONE` says ([`crate::ENV_ZONE`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    /// `off`, `0`, `false`, `no`: no names.
    Off,
    /// `on`, `1`, `true`, `yes`: the machine is taken as set up, for a resolver doze does not recognise.
    On,
    /// Nothing, or another word: the machine is looked at.
    Unsaid,
}

impl Switch {
    /// Reads the variable's value.
    #[must_use]
    pub fn of(value: Option<&str>) -> Switch {
        match value.unwrap_or_default().trim().to_lowercase().as_str() {
            "off" | "0" | "false" | "no" => Switch::Off,
            "on" | "1" | "true" | "yes" => Switch::On,
            _ => Switch::Unsaid,
        }
    }

    /// This process's own.
    #[must_use]
    pub fn here() -> Switch {
        Switch::of(std::env::var(crate::ENV_ZONE).ok().as_deref())
    }
}

/// Whether this machine leads the names of one doze home to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lead {
    /// It does, or `DOZE_ZONE=on` says so.
    Here,
    /// `DOZE_ZONE` switches names off.
    SwitchedOff,
    /// It was never set up, or for another doze home.
    NotSetUp,
}

impl Lead {
    /// This machine's, for the names of `home`. A test's home is never led to: the machine is not asked.
    #[must_use]
    pub fn of(home: &Path, switch: Switch) -> Lead {
        Lead::within(home, switch, NOW)
    }

    fn within(home: &Path, switch: Switch, recent: Duration) -> Lead {
        Lead::decided(switch, || {
            !doze_os::guard::kept_from_the_machine() && set_up(home, &|p| PathBuf::from(p), recent)
        })
    }

    /// The answer from what the switch says, and only without it what `set_up` says of the machine.
    pub fn decided(switch: Switch, set_up: impl FnOnce() -> bool) -> Lead {
        match switch {
            Switch::Off => Lead::SwitchedOff,
            Switch::On => Lead::Here,
            Switch::Unsaid if set_up() => Lead::Here,
            Switch::Unsaid => Lead::NotSetUp,
        }
    }
}

/// How far a `.doze` name gets on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Here {
    /// Nowhere: the names are not set up, or their network daemon is not running, or they are switched off.
    #[default]
    Off,
    /// They resolve, each with its port (`web.containers.doze:8080`): nothing holds the front door.
    Ports,
    /// With no port too: `http://web.containers.doze`, and `https://` once this machine trusts doze's certificate.
    Fronted,
}

impl Here {
    /// Whether a name reaches anything here.
    #[must_use]
    pub fn named(self) -> bool {
        self != Here::Off
    }

    /// Whether a web server's name needs no port.
    #[must_use]
    pub fn fronted(self) -> bool {
        self == Here::Fronted
    }

    /// The answer from its parts: whether names are led and served here, and whether the front door is held.
    #[must_use]
    pub fn of(works: bool, fronted: bool) -> Here {
        match (works, fronted) {
            (false, _) => Here::Off,
            (true, false) => Here::Ports,
            (true, true) => Here::Fronted,
        }
    }

    /// This machine's, for the names of `home`.
    #[must_use]
    pub fn at(home: &Path) -> Here {
        Here::served(home, Lead::within(home, Switch::here(), A_WHILE))
    }

    /// [`Here::at`], with the system's files where `at` has them (a test's root).
    #[must_use]
    pub fn read(home: &Path, at: &dyn Fn(&str) -> PathBuf) -> Here {
        let lead = Lead::decided(Switch::here(), || set_up(home, at, A_WHILE));
        Here::served(home, lead)
    }

    /// Where names have addresses of the network daemon's (macOS), it has to run. Elsewhere they are this machine's own
    /// loopback, which needs nobody.
    fn served(home: &Path, lead: Lead) -> Here {
        let net = crate::Net::native();
        let works = lead == Lead::Here && (!net.virtual_ || crate::zone_usable(home, net));
        Here::of(
            works,
            works && crate::peek(home).front_door_port().is_some(),
        )
    }
}

/// How old an answer of another program may be: for a stack that starts, only what one command asked already; for a list
/// that is looked at again and again, a good while.
const NOW: Duration = Duration::from_secs(2);
const A_WHILE: Duration = Duration::from_secs(60);

/// The network daemon's job, as each system keeps it.
#[cfg(not(target_os = "linux"))]
const JOB: &str = crate::MAC_NETD_JOB;
#[cfg(target_os = "linux")]
const JOB: &str = "/etc/systemd/system/doze-netd.service";

/// Whether the system sends the zone to doze, and the network daemon there is for the registry of `home`. Without a job
/// that can be read it is not said to be another's: whichever doze program holds the resolver then answers, from its home.
fn set_up(home: &Path, at: &dyn Fn(&str) -> PathBuf, recent: Duration) -> bool {
    zone_routed(at, recent) && serves_another(&at(JOB), home).is_none()
}

#[cfg(target_os = "macos")]
fn zone_routed(at: &dyn Fn(&str) -> PathBuf, _: Duration) -> bool {
    routed(&at(crate::MAC_RESOLVER_DIR))
}

/// Asked of another program there (`resolvectl`), so an answer is kept for a moment.
#[cfg(all(not(target_os = "macos"), feature = "serve"))]
fn zone_routed(_: &dyn Fn(&str) -> PathBuf, recent: Duration) -> bool {
    use std::sync::Mutex;
    use std::time::Instant;
    static LOOKED: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut looked = LOOKED.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((at, routed)) = *looked
        && at.elapsed() < recent
    {
        return routed;
    }
    let routed = crate::trust_store::domain_routed(crate::SUFFIX).0;
    *looked = Some((Instant::now(), routed));
    routed
}

/// A program that serves no names (`dzc` on Linux, where the engine alone gives containers none) cannot ask, and has no
/// name to show: only the front door is judged.
#[cfg(all(not(target_os = "macos"), not(feature = "serve")))]
fn zone_routed(_: &dyn Fn(&str) -> PathBuf, _: Duration) -> bool {
    true
}

/// The doze home the network daemon's `job` serves, when it can be read and is not `home`.
#[must_use]
pub fn serves_another(job: &Path, home: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(job).ok()?;
    another_in(&text, home)
}

fn another_in(job: &str, home: &Path) -> Option<PathBuf> {
    let theirs = home_in(job)?;
    // The same folder by another spelling is the same home.
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    let same = theirs == home || (real(&theirs).is_some() && real(&theirs) == real(home));
    (!same).then_some(theirs)
}

/// The doze home a job's text says the daemon serves: the folder of the registry among its arguments, a launchd job's or
/// a systemd unit's.
pub(crate) fn home_in(job: &str) -> Option<PathBuf> {
    let launchd = job
        .split("<string>")
        .skip(1)
        .filter_map(|s| s.split_once("</string>").map(|(a, _)| unescaped(a)));
    launchd
        .chain(unit_serves(job))
        .map(PathBuf::from)
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n == crate::registry::FILE_NAME)
        })
        .and_then(|p| p.parent().map(Path::to_path_buf))
}

/// The registry a systemd unit's daemon serves: the last argument of its ExecStart line, whose folder's name may have a
/// space in it.
// fuzz:parser fuzz_setup
pub fn netd_serves(unit: &str) -> Option<&str> {
    let exec = unit.lines().find_map(|l| l.strip_prefix("ExecStart="))?;
    exec.get(exec.find(" /")? + 1..).map(str::trim_end)
}

/// [`netd_serves`], the argument read as systemd reads it: in quotes with escapes when its folder's name is not plain
/// (`setup::linux_units::word`).
pub(crate) fn unit_serves(unit: &str) -> Option<String> {
    let exec = unit.lines().find_map(|l| l.strip_prefix("ExecStart="))?;
    let Some(at) = exec.rfind(" \"/") else {
        return netd_serves(unit).map(str::to_owned);
    };
    let quoted = exec.get(at + 2..)?.trim_end().strip_suffix('"')?;
    let mut out = Vec::new();
    let mut rest = quoted.bytes();
    while let Some(b) = rest.next() {
        out.push(match b {
            b'%' | b'$' => rest.next()?,
            b'\\' => match rest.next()? {
                b'x' => {
                    let hex = [rest.next()?, rest.next()?];
                    u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?
                }
                c => c,
            },
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

/// Text out of a launchd job, as it was before it was written in XML.
pub(crate) fn unescaped(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

/// macOS: whether the zone's route is in `resolver_dir` and points at this zone's resolver.
#[must_use]
pub fn routed(resolver_dir: &Path) -> bool {
    std::fs::read_to_string(resolver_dir.join(crate::SUFFIX)).is_ok_and(|t| points_here(&t))
}

/// The port the zone's resolver listens on, as a resolver file spells it.
pub(crate) fn resolver_port() -> String {
    let addr = crate::resolver_addr();
    addr.rsplit_once(':')
        .map(|(_, p)| p.to_string())
        .unwrap_or(addr)
}

/// Whether a resolver file's text points at this zone's resolver.
pub(crate) fn points_here(text: &str) -> bool {
    text.contains("127.0.0.1") && text.contains(&resolver_port())
}

#[cfg(test)]
#[path = "here_tests.rs"]
mod tests;
