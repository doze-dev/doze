//! macOS: install the network daemon, and route the zone to the resolver over unicast DNS.
//!
//! The daemon gives every service an address of its own (`pool.rs` says why it is a daemon and not a pool of loopback
//! aliases). The unicast route is not optional, and the reason is easy to lose: macOS getaddrinfo drops loopback
//! addresses other than 127.0.0.1 when they are learned over mDNS, as a security guard. So per-service addresses cannot
//! be published over Bonjour: they have to come from a real DNS server, which is what /etc/resolver/doze points at.
//! Anyone reaching for mDNS to avoid the setup step will find names that resolve everywhere except where it matters.

use super::run::shell_quote;
use super::standing::{BY_KEY, Build, Installed, PROGRAM_KEY, build_of, by_anyone, version_in};
use super::{By, NetdState, Options, Plan, Setup, Shell, Status, Step};
use crate::netd::VERSION_DARWIN;
use crate::pool::Net;
use crate::{Error, SUFFIX};
use std::path::{Path, PathBuf};
use std::time::Duration;

const LABEL: &str = "dev.doze.netd";
const NETD_VERSION_KEY: &str = "DOZE_NETD_VERSION";
const FIXD_VERSION_KEY: &str = "DOZE_FIXD_VERSION";

fn stamp() -> String {
    format!("<key>{NETD_VERSION_KEY}</key><string>{VERSION_DARWIN}</string>")
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The launchd job: starts the daemon at boot and starts it again when it fails, told the registry to translate from
/// and the user to run as once the interface is up. Its version stamp tells a later setup whether the daemon is this
/// build's. A block another program holds is waited out in the daemon (`netd::wait_for_block`), so it never exits
/// for that; the job restarts it after a crash.
pub(crate) fn launchd_plist(s: &Setup, uid: u32, gid: u32) -> String {
    let mut args = vec![s.paths.helper.display().to_string()];
    args.extend(s.daemon.args.iter().cloned());
    args.push(s.registry().display().to_string());
    args.push(uid.to_string());
    args.push(gid.to_string());
    let args: String = args
        .iter()
        .map(|a| format!("    <string>{}</string>\n", xml_escape(a)))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ThrottleInterval</key><integer>10</integer>
  <key>StandardErrorPath</key><string>{log}</string>
  <key>SoftResourceLimits</key>
  <dict><key>NumberOfFiles</key><integer>{FILES}</integer></dict>
  <key>EnvironmentVariables</key>
  <dict><key>{BY_KEY}</key><string>{by}</string><key>{PROGRAM_KEY}</key><string>{program}</string>{stamp}</dict>
  <key>ProgramArguments</key>
  <array>
{args}  </array>
</dict>
</plist>
"#,
        log = xml_escape(&s.paths.helper_log.display().to_string()),
        by = s.by.word(),
        program = xml_escape(&s.daemon.program.display().to_string()),
        stamp = stamp(),
    )
}

/// How many files the daemon may have open: its front door takes two for each connection, and launchd gives a daemon
/// 256 unless its job says more. The door keeps to a part of it (`room.rs`).
const FILES: u32 = 4096;

fn fixd_stamp() -> String {
    format!(
        "<key>{FIXD_VERSION_KEY}</key><string>{}</string>",
        crate::fixd::VERSION
    )
}

/// The repair helper's launchd job (`crate::fixd`): the daemon's root-owned copy of the program, started with
/// `--doze-fixd <uid> <port>` by launchd when someone connects to its socket, and never otherwise (no `RunAtLoad`, no
/// `KeepAlive`): it exits when idle. The socket is the person's, mode 0600 (`SockPathOwner`, `SockPathMode`, decimal
/// 384), in /var/run, which only root writes; fixd checks each peer's uid against the same uid besides.
///
/// `ThrottleInterval` 1: launchd's default (10 s) holds back a start that comes within 10 s of the last one, and
/// fixd exits after 5 s idle, so an ask 5-10 s after the last start waited for launchd past the client's timeout
/// (seen on the owner's Mac, 2026-11-30: both refused asks logged exactly 10 s after the start before).
pub(crate) fn fixd_plist(s: &Setup, uid: u32) -> String {
    let args: String = [
        s.paths.helper.display().to_string(),
        crate::fixd::ARG.to_owned(),
        uid.to_string(),
        crate::trust_store::mac_resolver_port(),
    ]
    .iter()
    .map(|a| format!("    <string>{}</string>\n", xml_escape(a)))
    .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{label}</string>
  <key>ThrottleInterval</key><integer>1</integer>
  <key>StandardErrorPath</key><string>{log}</string>
  <key>EnvironmentVariables</key>
  <dict>{stamp}</dict>
  <key>Sockets</key>
  <dict>
    <key>{name}</key>
    <dict>
      <key>SockPathName</key><string>{socket}</string>
      <key>SockPathOwner</key><integer>{uid}</integer>
      <key>SockPathGroup</key><integer>0</integer>
      <key>SockPathMode</key><integer>384</integer>
    </dict>
  </dict>
  <key>ProgramArguments</key>
  <array>
{args}  </array>
</dict>
</plist>
"#,
        label = crate::fixd::LABEL,
        log = crate::fixd::LOG,
        stamp = fixd_stamp(),
        name = crate::fixd::SOCKET_NAME,
        socket = crate::fixd::SOCKET,
    )
}

/// This build's versions of the daemon and the repair helper.
pub(crate) fn versions() -> (u32, u32) {
    (
        VERSION_DARWIN.parse().unwrap_or(0),
        crate::fixd::VERSION.parse().unwrap_or(0),
    )
}

/// What is installed; `None` with no daemon job.
pub(crate) fn installed(s: &Setup) -> Option<Installed> {
    let job = std::fs::read_to_string(&s.paths.launchd_job).ok()?;
    let fixd = std::fs::read_to_string(&s.paths.fixd_job).ok();
    Some(Installed {
        netd: version_in(&job, NETD_VERSION_KEY),
        fixd: fixd.map(|f| version_in(&f, FIXD_VERSION_KEY)),
        build: build_of(&s.paths.helper),
    })
}

fn resolver_file(s: &Setup) -> PathBuf {
    s.paths.resolver_dir.join(SUFFIX)
}

fn resolver_installed(s: &Setup) -> bool {
    crate::here::routed(&s.paths.resolver_dir)
}

/// Whether a live daemon translates from this zone's registry (the one that wrote its pid beside it), and its interface
/// holds the gateway: binding the gateway address succeeds only when an interface of this machine has it.
fn gateway_up(s: &Setup) -> bool {
    crate::listen::zone_usable(&s.home, Net::native())
}

pub(crate) fn check(s: &Setup) -> Status {
    let mut up = gateway_up(s);
    let mut detail = format!("{} served by the doze network daemon", Net::native().cidr());
    if !up {
        detail =
            "the doze network daemon is not running — services cannot hold canonical ports".into();
        if s.paths.launchd_job.exists() {
            detail.push_str(&format!(" (see {})", s.paths.helper_log.display()));
        }
    } else {
        match s.netd_state() {
            // What runs is a copy made at setup, so it stays as it was until setup is run again.
            NetdState::Old(why) => {
                up = false;
                detail = why.into();
            }
            NetdState::Newer => detail.push_str(NEWER),
            NetdState::Left => detail.push_str(LEFT),
            NetdState::Current | NetdState::Absent => {}
        }
    }
    let file = resolver_file(s);
    let routed = resolver_installed(s);
    let route = if routed {
        format!("{} → {}", file.display(), crate::resolver_addr())
    } else {
        format!("{} missing — .{SUFFIX} will not resolve", file.display())
    };
    Status {
        platform: "darwin".into(),
        steps: vec![
            Step::new("network", up, detail),
            Step::new("resolver route", routed, route),
        ],
    }
}

/// Added to the network line when a newer doze installed the daemon.
const NEWER: &str = " (installed by a newer doze, and left as it is)";
/// The same for an older one's that is left to it.
const LEFT: &str =
    " (installed by the older doze that is here, and left to it: updating doze updates it)";

/// Whether setup leaves the installed program and its jobs alone: they are a newer doze's, or, for `dzc`, another
/// program's of this version. What is missing around them (the daemon stopped, the route gone) is still put back.
fn kept(s: &Setup) -> bool {
    match s.netd_state() {
        NetdState::Newer | NetdState::Left => true,
        NetdState::Current => s.by == By::Containers && build_of(&s.paths.helper) == Build::Other,
        NetdState::Absent | NetdState::Old(_) => false,
    }
}

/// Whether setup has work to do: everything checks out (the daemon serving, the route there), both jobs are this
/// build's, word for word, and the installed program is this build of the helper code. Any one not so: install.
/// The program is compared too: an upgrade of doze leaves both jobs the same and the program not, and checking the
/// jobs alone once left yesterday's netd and fixd running after "already set up".
pub(crate) fn install_needed(checks_ok: bool, jobs_same: bool, helper_same: bool) -> bool {
    !(checks_ok && jobs_same && helper_same)
}

pub(crate) fn install_plan(s: &Setup) -> Result<Option<Plan>, Error> {
    // Another home's names: a newer doze's daemon is not taken from it, and dzc takes nobody's.
    if (s.by == By::Containers || s.netd_state() == NetdState::Newer)
        && let Some(other) = s.serves_another()
    {
        return Err(Error::Setup(format!(
            "the names on this Mac are set up for another doze home ({}), and one home is served at a time",
            other.display()
        )));
    }
    if kept(s) {
        return match check(s).ok() && !s.fixd_missing() {
            true => Ok(None),
            false => keeping_plan(s).map(Some),
        };
    }
    let (uid, gid) = s.person()?;
    let plist = launchd_plist(s, uid, gid);
    let fixd = fixd_plist(s, uid);
    let same = |path: &Path, want: &str| std::fs::read_to_string(path).is_ok_and(|cur| cur == want);
    let netd_same = std::fs::read_to_string(&s.paths.launchd_job)
        .is_ok_and(|cur| by_anyone(&cur) == by_anyone(&plist));
    let jobs_same = netd_same && same(&s.paths.fixd_job, &fixd);
    let helper_same = !crate::helper_build::differs(&s.paths.helper);
    if !install_needed(check(s).ok(), jobs_same, helper_same) {
        return Ok(None);
    }
    Ok(Some(plan_for(s, &plist, &fixd)))
}

/// Waits, ten seconds at most, until launchd has let a job go: `bootout` returns while the job is still being taken
/// down, and a `bootstrap` of the same label in that moment fails and leaves nothing loaded.
const GONE: &str = r#"gone() { n=0; while launchctl print "system/$1" >/dev/null 2>&1 && [ $n -lt 100 ]; do n=$((n+1)); sleep 0.1; done; }"#;

/// The install script. The daemon is a copy of the program, so it does not vanish when the program is upgraded or
/// moved; bootout before bootstrap, so re-running setup restarts a daemon that is already there on the new copy. The copy
/// is made beside the one that is there and renamed over it: macOS kills a program whose file is written over. The
/// repair helper's job goes in beside it, on the same copy (launchd starts it only when asked).
pub(crate) fn plan_for(s: &Setup, plist: &str, fixd: &str) -> Plan {
    let p = &s.paths;
    let (job, old, helper) = (q(&p.launchd_job), q(&p.old_launchd_job), q(&p.helper));
    let fixd_job = q(&p.fixd_job);
    let helper_dir = q(p.helper.parent().unwrap_or(Path::new("/")));
    let script = format!(
        "set -e
{GONE}
launchctl bootout system {job} 2>/dev/null || true
launchctl bootout system {fixd_job} 2>/dev/null || true
launchctl bootout system {old} 2>/dev/null || true
gone {LABEL}
gone {fixd_label}
rm -f {old}
mkdir -p {helper_dir}
rm -f {copy}
cp {program} {copy}
chown root:wheel {copy}
chmod 755 {copy}
mv -f {copy} {helper}
printf '%s' {plist} > {job}
launchctl bootstrap system {job}
{fixd}{route}",
        plist = shell_quote(plist),
        program = shell_quote(&s.daemon.program.display().to_string()),
        copy = shell_quote(&format!("{}.new", p.helper.display())),
        fixd_label = crate::fixd::LABEL,
        fixd = fixd_lines(s, fixd),
        route = route_lines(s),
    );
    Plan {
        what: format!(
            "install the doze network daemon and its repair helper, and route .{SUFFIX} to the resolver"
        ),
        shell: Shell::Sh,
        script,
        as_user: String::new(),
        as_user_before: String::new(),
    }
}

/// The zone's route written and taken up.
fn route_lines(s: &Setup) -> String {
    format!(
        "mkdir -p {}\n{}\n{}\n",
        q(&s.paths.resolver_dir),
        super::trust_scripts::mac_write_route(
            &resolver_file(s).display().to_string(),
            &crate::trust_store::mac_route_tmp(&s.paths.resolver_dir, SUFFIX)
                .display()
                .to_string(),
            &crate::trust_store::mac_resolver_port()
        )
        .join("\n"),
        super::trust_scripts::mac_reload().join("\n"),
    )
}

/// Puts back what is missing around a daemon that is kept ([`kept`]): its own job started again, on its own program,
/// the repair helper's job beside it when that is gone, and the route written.
fn keeping_plan(s: &Setup) -> Result<Plan, Error> {
    let job = q(&s.paths.launchd_job);
    let fixd = match s.fixd_missing() {
        true => fixd_lines(s, &fixd_plist(s, s.person()?.0)),
        false => String::new(),
    };
    Ok(Plan::root(
        format!(
            "start the doze network daemon that is installed again, and route .{SUFFIX} to the resolver"
        ),
        Shell::Sh,
        format!(
            "set -e
{GONE}
launchctl bootout system {job} 2>/dev/null || true
gone {LABEL}
launchctl bootstrap system {job}
{fixd}{}",
            route_lines(s)
        ),
    ))
}

/// The repair helper's job written and loaded.
fn fixd_lines(s: &Setup, plist: &str) -> String {
    format!(
        "printf '%s' {plist} > {job}
rm -f {socket}
launchctl bootstrap system {job}
",
        plist = shell_quote(plist),
        job = q(&s.paths.fixd_job),
        socket = shell_quote(crate::fixd::SOCKET),
    )
}

fn q(p: &Path) -> String {
    shell_quote(&p.display().to_string())
}

/// launchd starts the daemon asynchronously, so the interface can appear a beat after launchctl returns.
pub(crate) fn after_install(s: &Setup, o: &mut Options<'_>) -> Result<(), Error> {
    for _ in 0..40 {
        if gateway_up(s) {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    if !gateway_up(s) {
        return Err(Error::Setup(format!(
            "setup ran but the network daemon did not come up — see {}, then check again",
            s.paths.helper_log.display()
        )));
    }
    writeln!(
        o.out,
        "✓ network daemon running and *.{SUFFIX} routed to the resolver"
    )?;
    Ok(())
}

pub(crate) fn uninstall_plan(s: &Setup, cleanup: &[String]) -> Plan {
    let p = &s.paths;
    let (job, old, helper) = (q(&p.launchd_job), q(&p.old_launchd_job), q(&p.helper));
    let mut script = format!(
        "launchctl bootout system {job} 2>/dev/null || true
launchctl bootout system {fixd_job} 2>/dev/null || true
launchctl bootout system {old} 2>/dev/null || true
rm -f {netd_log} {netd_log}.1 {job} {fixd_job} {old} {helper} {socket} {state} {log} {log}.1
rm -f {}
rm -f {etc}/.doze-resolver-*.tmp
{}
",
        q(&resolver_file(s)),
        super::trust_scripts::mac_reload().join("\n"),
        etc = q(p.resolver_dir.parent().unwrap_or(&p.resolver_dir)),
        fixd_job = q(&p.fixd_job),
        socket = shell_quote(crate::fixd::SOCKET),
        state = shell_quote(crate::fixd::STATE),
        log = shell_quote(crate::fixd::LOG),
        netd_log = q(&p.helper_log),
    );
    for line in cleanup {
        script.push_str(line);
        script.push('\n');
    }
    Plan {
        what: "remove the network daemon, the resolver route, the domains' routes and the certificate authority"
            .into(),
        shell: Shell::Sh,
        script,
        as_user: String::new(),
        as_user_before: String::new(),
    }
}
