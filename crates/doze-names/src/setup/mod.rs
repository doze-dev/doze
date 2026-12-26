//! Machine setup: the one-time, privileged work that makes `.doze` resolve (feature `setup`).
//!
//! Any doze program can run it and running it twice changes nothing, so `doze dns-setup`, `doze-aws dns-setup` and
//! `doze-kafka dns-setup` are the same command: whichever one is installed can set the machine up.
//!
//! Everything privileged happens in one script under one prompt, and every part is reported on its own by
//! [`Setup::check`], which needs no privilege, so a half-finished install says which half. The parts are data: each
//! system's module turns what it found on the machine into the steps of the check and the lines of the script, from
//! one list, so the prompt's words, the script and the report cannot drift apart. The script builders are plain
//! functions of what was found, so every system's script is tested on every system.
//!
//! - macOS (`mac.rs`): the network daemon (launchd) and `/etc/resolver/doze`.
//! - Linux (`linux.rs`): the `doze0` interface with 192.0.2.53, the systemd-resolved or dnsmasq route, the daemon's
//!   systemd unit, the marked `/etc/hosts` block and the privileged-port sysctl.
//! - Windows (`windows.rs`): a Name Resolution Policy Table rule sending `.doze` to the resolver.

mod by;
#[cfg(any(test, feature = "fake-store"))]
pub mod fake;
pub mod forget;
pub mod hosts;
mod linux;
mod linux_units;
mod mac;
mod parts;
mod remains;
mod run;
mod standing;
pub mod trust;
mod trust_scripts;
mod who;
mod windows;

#[doc(hidden)]
pub use crate::here::netd_serves;
pub use by::By;
pub use parts::{CANCELLED, Refused, run_parts};
pub use run::{
    AS_YOU_FIRST_NOTE, AS_YOU_NOTE, How, MAC_DIALOG_CANCELLED, Options, UserPart, UserRefused,
    pasteable, run as run_plan, run_as_user, shell_quote, user_outcome,
};
#[doc(hidden)]
pub use trust_scripts::{mac_remove_trust, routes_written};
pub use who::setup_user;

use crate::Error;
use std::fmt;
use std::path::{Path, PathBuf};

/// What a person loses while the network daemon that runs is an older doze's (it is a copy made at setup, so it stays
/// as it was until setup runs again): said beside the check, so "run setup again" has a reason.
pub const OLDER_NETD: &str = "the doze network daemon is from an older doze — doze doctor --fix (one password) \
     installs this one; until then a stack's names can read as \"no such name\" for a while after a restart \
     (ENOTFOUND), and https:// to a name may not reach the front door";

/// What a person reads when the installed network daemon and repair helper are another build of their code than
/// this doze's (an upgrade, or a doze built from other sources): their job is the same, the program is not.
pub const OLDER_BUILD: &str = "the network daemon is an older build: doze dns-setup updates it (one password; \
     doze doctor --fix does the same)";

/// The network daemon's job on macOS ([`Setup::netd_state`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetdState {
    /// No job installed (never set up, or not macOS).
    Absent,
    /// Installed by an older doze or another build of it: setup's to do again, and why ([`OLDER_NETD`], [`OLDER_BUILD`]).
    Old(&'static str),
    /// Installed by a newer doze than this one: never replaced by this one's.
    Newer,
    /// This build's, or one as good ([`By::replaces_other_builds`]).
    Current,
    /// Installed by an older doze that is still used here, and left to it ([`Setup::leaves_older`]).
    Left,
}

/// Who set the names up, as the network daemon's job records it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetUpBy {
    pub by: By,
    /// The program it was done with, a copy of which is the daemon; `None` in a job from before this was recorded.
    pub program: Option<PathBuf>,
}

/// One part of the setup, reported on its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub name: String,
    pub done: bool,
    pub detail: String,
}

impl Step {
    pub(crate) fn new(name: &str, done: bool, detail: impl Into<String>) -> Step {
        Step {
            name: name.to_string(),
            done,
            detail: detail.into(),
        }
    }
}

/// What [`Setup::check`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub platform: String,
    pub steps: Vec<Step>,
}

impl Status {
    /// Whether every step is in place (and there is at least one).
    pub fn ok(&self) -> bool {
        !self.steps.is_empty() && self.steps.iter().all(|s| s.done)
    }
}

impl fmt::Display for Status {
    /// One line per step.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for st in &self.steps {
            let mark = if st.done { "✓" } else { "✗" };
            writeln!(f, "{mark} {:<22} {}", st.name, st.detail)?;
        }
        Ok(())
    }
}

/// The shell a privileged script is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    /// `sh`, on macOS and Linux.
    Sh,
    /// Windows PowerShell 5.1, which every Windows since 10 has.
    PowerShell,
}

/// The one privileged script of a run, and what it is for in a few words (the prompt says them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub what: String,
    pub shell: Shell,
    /// What runs as root, under the one prompt. Empty when all there is to do is the person's ([`Plan::as_user`], [`Plan::as_user_before`]).
    pub script: String,
    /// What runs as the person, in their own login session, once `script` has run: macOS's admin trust settings,
    /// which only macOS's own authorization dialog can change. As root in a script with no window to show that dialog
    /// in (the app's administrator prompt), the change is refused ("no user interaction was possible"), so it is never
    /// part of `script`. Empty on every other system.
    pub as_user: String,
    /// What runs as the person before `script`, for the same reason: macOS's admin trust settings removed while the
    /// certificates are still there, so a cancelled dialog leaves the root trusted and in the keychain, as it was,
    /// and the rest of the plan does not run. Empty on every other system.
    pub as_user_before: String,
}

impl Plan {
    /// A plan whose every line runs as root.
    pub fn root(what: impl Into<String>, shell: Shell, script: impl Into<String>) -> Plan {
        Plan {
            what: what.into(),
            shell,
            script: script.into(),
            as_user: String::new(),
            as_user_before: String::new(),
        }
    }
}

/// The system, decided at run time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Mac,
    Linux,
    Windows,
    Other,
}

impl Os {
    /// This machine's.
    pub fn native() -> Os {
        if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(target_os = "linux") {
            Os::Linux
        } else if cfg!(target_os = "windows") {
            Os::Windows
        } else {
            Os::Other
        }
    }
}

/// Every system file setup reads or writes, so a test (or a packager's staging root) can move them all and nothing in
/// a test run ever touches the real ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub hosts: PathBuf,
    pub resolv_conf: PathBuf,
    /// macOS: where a domain's resolver file goes (`/etc/resolver`).
    pub resolver_dir: PathBuf,
    /// macOS: the daemon's launchd job, the copy it runs, its log, and the job from before the daemon.
    pub launchd_job: PathBuf,
    pub helper: PathBuf,
    pub helper_log: PathBuf,
    pub old_launchd_job: PathBuf,
    /// macOS: the repair helper's launchd job (`crate::fixd`).
    pub fixd_job: PathBuf,
    /// Linux: the sysctl drop-in, dnsmasq's drop-in folder, the zone's interface unit, the daemon's unit and copy.
    pub sysctl: PathBuf,
    pub dnsmasq_dir: PathBuf,
    pub zone_unit: PathBuf,
    pub netd_unit: PathBuf,
    pub netd_program: PathBuf,
    /// Linux: what the kernel lets an unprivileged process bind from.
    pub port_start: PathBuf,
    /// Where doze links itself so a terminal finds it (`/usr/local/bin/doze`), and where Homebrew puts its doze: the
    /// places a terminal looks after its `PATH` (doctor's `path` check).
    pub path_link: PathBuf,
    pub homebrew_doze: PathBuf,
}

impl Paths {
    /// The real ones.
    pub fn system() -> Paths {
        Paths::under(Path::new("/"))
    }

    /// Every path re-rooted under `root`.
    pub fn under(root: &Path) -> Paths {
        let p = |s: &str| root.join(s);
        Paths {
            hosts: p("etc/hosts"),
            resolv_conf: p("etc/resolv.conf"),
            resolver_dir: p("etc/resolver"),
            launchd_job: p(crate::MAC_NETD_JOB.trim_start_matches('/')),
            helper: p("Library/PrivilegedHelperTools/dev.doze.netd"),
            helper_log: p("var/log/doze-netd.log"),
            old_launchd_job: p("Library/LaunchDaemons/dev.doze.loopback.plist"),
            fixd_job: p("Library/LaunchDaemons/dev.doze.fixd.plist"),
            sysctl: p("etc/sysctl.d/60-doze.conf"),
            dnsmasq_dir: p("etc/dnsmasq.d"),
            zone_unit: p("etc/systemd/system/doze-names.service"),
            netd_unit: p("etc/systemd/system/doze-netd.service"),
            netd_program: p("usr/local/libexec/doze-netd"),
            port_start: p("proc/sys/net/ipv4/ip_unprivileged_port_start"),
            path_link: p("usr/local/bin/doze"),
            homebrew_doze: p("opt/homebrew/bin/doze"),
        }
    }
}

/// The program setup installs as the network daemon: a copy of it, started with `args` and then the registry (and on
/// macOS the uid and gid to drop to).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Daemon {
    pub program: PathBuf,
    pub args: Vec<String>,
}

impl Daemon {
    /// This program, started with [`crate::HELPER_ARG`]: it must turn into the daemon when it sees that argument, as
    /// the `doze-names` binary does. A copy, so it does not vanish when the program is upgraded or moved.
    pub fn this_program() -> Result<Daemon, Error> {
        let program = std::env::current_exe().map_err(|e| {
            Error::Setup(format!(
                "cannot find this program to install as the daemon: {e}"
            ))
        })?;
        Ok(Daemon {
            program,
            args: vec![crate::HELPER_ARG.to_string()],
        })
    }
}

/// A machine to set up: which system, where its files are, whose zone the daemon serves, and what it runs.
#[derive(Debug, Clone)]
pub struct Setup {
    pub os: Os,
    pub paths: Paths,
    /// The names folder of the person running setup ([`crate::home`]).
    pub home: PathBuf,
    pub daemon: Daemon,
    /// The person running setup (also under sudo: [`setup_user`]); `None` where there are no numeric ids, or when
    /// run as root with no `SUDO_UID`.
    pub user: Option<(u32, u32)>,
    /// The program this is run from.
    pub by: By,
    /// Whether an older daemon that is installed is left as it is: for `dzc` on a machine whose doze is older. Put in
    /// place of it, this one would be replaced by that doze's at its next setup, and so on in turn.
    pub leaves_older: bool,
}

impl Setup {
    /// This machine, its real files, and the person running the program.
    pub fn native(daemon: Daemon) -> Setup {
        Setup {
            os: Os::native(),
            paths: Paths::system(),
            home: crate::home(),
            daemon,
            user: setup_user().ok(),
            by: By::Doze,
            leaves_older: false,
        }
    }

    /// The registry the daemon serves.
    pub(crate) fn registry(&self) -> PathBuf {
        self.home.join(crate::registry::FILE_NAME)
    }

    /// The person setup is for, or why it cannot know.
    pub(crate) fn person(&self) -> Result<(u32, u32), Error> {
        self.user.ok_or_else(|| {
            Error::Setup(
                "setup has to know whose services to serve: run it as yourself, not as root".into(),
            )
        })
    }

    /// Where the network daemon's job stands on macOS, as one answer: setup's check and plan, doctor's repairs and the
    /// stack daemon all read this (one-owner machine row 10).
    pub fn netd_state(&self) -> NetdState {
        if self.os != Os::Mac {
            return NetdState::Absent;
        }
        mac::installed(self).map_or(NetdState::Absent, |i| {
            standing::standing(i, mac::versions(), (self.by, self.leaves_older))
        })
    }

    /// macOS: whether the network daemon's job is installed and as good as this build's (a repair may start it; an
    /// older one needs setup again, which installs the repair helper too).
    pub fn netd_job_current(&self) -> bool {
        matches!(
            self.netd_state(),
            NetdState::Current | NetdState::Newer | NetdState::Left
        )
    }

    /// macOS: who set the names up; `None` when nobody has.
    pub fn set_up_by(&self) -> Option<SetUpBy> {
        let job = std::fs::read_to_string(&self.paths.launchd_job).ok()?;
        Some(standing::set_up_by(&job))
    }

    /// macOS: whether the network daemon is installed without the repair helper that goes beside it, so a repair that
    /// needs no password asks for one. Not for a daemon from before there was a helper (version 6), which has none in it.
    pub fn fixd_missing(&self) -> bool {
        self.os == Os::Mac && mac::installed(self).is_some_and(|i| i.netd >= 6 && i.fixd.is_none())
    }

    /// macOS: the doze home the installed network daemon serves, when it is not this one.
    pub fn serves_another(&self) -> Option<PathBuf> {
        crate::here::serves_another(&self.paths.launchd_job, &self.home)
    }

    /// macOS: the zone resolver's port the repair helper was installed with (its job's last argument), when its job
    /// is there and says one.
    pub fn fixd_port(&self) -> Option<u16> {
        let text = std::fs::read_to_string(&self.paths.fixd_job).ok()?;
        let args: Vec<&str> = text
            .split("<string>")
            .skip(1)
            .filter_map(|s| s.split_once("</string>").map(|(a, _)| a))
            .collect();
        let at = args.iter().position(|a| *a == crate::fixd::ARG)?;
        args.get(at + 2)?.parse().ok()
    }

    /// What is in place, without any privilege.
    pub fn check(&self) -> Status {
        match self.os {
            Os::Mac => mac::check(self),
            Os::Linux => linux::check(self, &linux::Facts::read(self)),
            Os::Windows => windows::check(&windows::Facts::read()),
            Os::Other => unsupported(),
        }
    }

    /// The script that sets the machine up; `None` when everything is in place already.
    pub fn install_plan(&self) -> Result<Option<Plan>, Error> {
        match self.os {
            Os::Mac => mac::install_plan(self),
            Os::Linux => linux::install_plan(self, &linux::Facts::read(self)).map(Some),
            Os::Windows => windows::install_plan(&windows::Facts::read()),
            Os::Other => Err(Error::Setup(NOT_HERE.into())),
        }
    }

    /// The script that removes everything an install wrote, and the domains' routes and the authority's trust.
    pub fn uninstall_plan(&self) -> Result<Plan, Error> {
        let (cleanup, before) = trust::cleanup_script(self.os, &self.home);
        let mut plan = match self.os {
            Os::Mac => mac::uninstall_plan(self, &cleanup),
            Os::Linux => linux::uninstall_plan(self, &cleanup)?,
            Os::Windows => windows::uninstall_plan(&cleanup),
            Os::Other => return Err(Error::Setup(NOT_HERE.into())),
        };
        if !before.is_empty() {
            plan.what.push_str("; ");
            plan.what.push_str(trust::MAC_UNTRUST_DIALOG);
        }
        plan.as_user_before = before;
        Ok(plan)
    }

    /// Sets the machine up, in one prompt; idempotent.
    pub fn install(&self, o: &mut Options<'_>) -> Result<(), Error> {
        let Some(plan) = self.install_plan()? else {
            writeln!(o.out, "✓ already set up — nothing to do")?;
            return Ok(());
        };
        run::run(o, &plan)?;
        if matches!(o.how, How::Print) {
            return Ok(());
        }
        match self.os {
            Os::Mac => mac::after_install(self, o),
            _ => {
                write!(o.out, "{}", self.check())?;
                if self.os == Os::Linux {
                    linux::after_install(self, o)?;
                }
                Ok(())
            }
        }
    }

    /// Removes everything an install wrote, in one prompt, then what the person owns: the authority's files and the
    /// routes record.
    pub fn uninstall(&self, o: &mut Options<'_>) -> Result<(), Error> {
        let plan = self.uninstall_plan()?;
        run::run(o, &plan)?;
        if !matches!(o.how, How::Print) {
            if let Some(kept) = trust::cleanup_after(&self.home, "setup uninstalled") {
                writeln!(o.out, "! {}", trust::untold_words(&kept))?;
            }
            writeln!(o.out, "✓ removed")?;
        }
        Ok(())
    }
}

const NOT_HERE: &str = ".doze names are not supported on this system: nothing was changed";

fn unsupported() -> Status {
    Status {
        platform: std::env::consts::OS.to_string(),
        steps: vec![Step::new("resolver", false, "not supported on this system")],
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(all(test, unix))]
mod hostile_tests;
