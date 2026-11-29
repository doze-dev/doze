//! macOS: install the network daemon, and route the zone to the resolver over unicast DNS.
//!
//! The daemon gives every service an address of its own (`pool.rs` says why it is a daemon and not a pool of loopback
//! aliases). The unicast route is not optional, and the reason is easy to lose: macOS getaddrinfo drops loopback
//! addresses other than 127.0.0.1 when they are learned over mDNS, as a security guard. So per-service addresses cannot
//! be published over Bonjour: they have to come from a real DNS server, which is what /etc/resolver/doze points at.
//! Anyone reaching for mDNS to avoid the setup step will find names that resolve everywhere except where it matters.

use super::run::shell_quote;
use super::who::job_outdated;
use super::{Options, Plan, Setup, Shell, Status, Step};
use crate::netd::VERSION_DARWIN;
use crate::pool::Net;
use crate::{Error, SUFFIX};
use std::path::{Path, PathBuf};
use std::time::Duration;

const LABEL: &str = "dev.doze.netd";

fn stamp() -> String {
    format!("<key>DOZE_NETD_VERSION</key><string>{VERSION_DARWIN}</string>")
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
  <key>EnvironmentVariables</key>
  <dict>{stamp}</dict>
  <key>ProgramArguments</key>
  <array>
{args}  </array>
</dict>
</plist>
"#,
        log = xml_escape(&s.paths.helper_log.display().to_string()),
        stamp = stamp(),
    )
}

fn fixd_stamp() -> String {
    format!(
        "<key>DOZE_FIXD_VERSION</key><string>{}</string>",
        crate::fixd::VERSION
    )
}

/// The repair helper's launchd job (`crate::fixd`): the daemon's root-owned copy of the program, started with
/// `--doze-fixd <uid> <port>` by launchd when someone connects to its socket, and never otherwise (no `RunAtLoad`, no
/// `KeepAlive`): it exits when idle. The socket is the person's, mode 0600 (`SockPathOwner`, `SockPathMode`, decimal
/// 384), in /var/run, which only root writes; fixd checks each peer's uid against the same uid besides.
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

/// Whether the job at `path` starts a daemon older than this build's.
pub(crate) fn netd_outdated(path: &Path) -> bool {
    job_outdated(path, &stamp())
}

fn resolver_file(s: &Setup) -> PathBuf {
    s.paths.resolver_dir.join(SUFFIX)
}

fn resolver_installed(s: &Setup) -> bool {
    std::fs::read_to_string(resolver_file(s)).is_ok_and(|t| crate::trust_store::mac_points_here(&t))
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
    } else if netd_outdated(&s.paths.launchd_job) {
        // What runs is a copy made at setup, so it stays as it was until setup is run again.
        up = false;
        detail = super::OLDER_NETD.into();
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

pub(crate) fn install_plan(s: &Setup) -> Result<Option<Plan>, Error> {
    let (uid, gid) = s.person()?;
    let plist = launchd_plist(s, uid, gid);
    let fixd = fixd_plist(s, uid);
    let same = |path: &Path, want: &str| std::fs::read_to_string(path).is_ok_and(|cur| cur == want);
    if check(s).ok() && same(&s.paths.launchd_job, &plist) && same(&s.paths.fixd_job, &fixd) {
        return Ok(None);
    }
    Ok(Some(plan_for(s, &plist, &fixd)))
}

/// The install script. The daemon is a copy of the program, so it does not vanish when the program is upgraded or
/// moved; bootout before bootstrap, so re-running setup restarts a daemon that is already there on the new copy. The
/// repair helper's job goes in beside it, on the same copy (launchd starts it only when asked).
pub(crate) fn plan_for(s: &Setup, plist: &str, fixd: &str) -> Plan {
    let p = &s.paths;
    let (job, old, helper) = (q(&p.launchd_job), q(&p.old_launchd_job), q(&p.helper));
    let fixd_job = q(&p.fixd_job);
    let helper_dir = q(p.helper.parent().unwrap_or(Path::new("/")));
    let resolver_dir = q(&p.resolver_dir);
    let port = crate::trust_store::mac_resolver_port();
    let script = format!(
        "set -e
launchctl bootout system {job} 2>/dev/null || true
launchctl bootout system {fixd_job} 2>/dev/null || true
launchctl bootout system {old} 2>/dev/null || true
rm -f {old}
mkdir -p {helper_dir}
cp -f {program} {helper}
chown root:wheel {helper}
chmod 755 {helper}
cat > {job} <<'PLIST'
{plist}PLIST
launchctl bootstrap system {job}
cat > {fixd_job} <<'PLIST'
{fixd}PLIST
rm -f {socket}
launchctl bootstrap system {fixd_job}
mkdir -p {resolver_dir}
{write}
{reload}
",
        program = shell_quote(&s.daemon.program.display().to_string()),
        socket = shell_quote(crate::fixd::SOCKET),
        write = super::trust_scripts::mac_write_route(
            &resolver_file(s).display().to_string(),
            &crate::trust_store::mac_route_tmp(&p.resolver_dir, SUFFIX)
                .display()
                .to_string(),
            &port
        )
        .join("\n"),
        reload = super::trust_scripts::mac_reload().join("\n"),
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
rm -f {job} {fixd_job} {old} {helper} {socket} {state} {log} {log}.1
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
