//! macOS: a route is a file in /etc/resolver named after the domain, which the system consults for that name and
//! everything under it (resolver(5)), the way /etc/resolver/doze routes the zone. The authority is a trusted root in
//! the System keychain; Safari and Chrome read it, and Firefox 120 and later do too.
//!
//! Trust is checked the way the keychain checks it, with verify-cert, not by whether the certificate is present: a root
//! can be in the keychain and not trusted, or trusted and then not. The basic policy is the one a root passes when
//! trusted (the ssl policy demands transparency logs of a root given as a leaf, so it fails for every root, public ones
//! included).

use super::{CA_COMMON_NAME, output, valid_fingerprint};
use crate::ca::Ca;
use std::path::Path;

pub(crate) const SYSTEM_KEYCHAIN: &str = "/Library/Keychains/System.keychain";
pub(crate) const RESOLVER_DIR: &str = crate::MAC_RESOLVER_DIR;
/// Has configd read /etc/resolver again now: a notify of a key its IPMonitor watches (`State:/Network/PrivateDNS`)
/// sets its dnsinfo-changed flag, and it re-reads the folder's files. configd is meant to see the folder change by
/// itself (an FSEvents stream, `dns-configuration.c`), but that stream can die (seen on the owner's Mac, configd up 50
/// days: no "/etc/resolver changed" in the log at all), and then a new or removed route is only read at the next
/// unrelated network event, 6 s to well over a minute later. Proven there: listed 100 ms after this, three of three.
/// Not specific to that Mac: any whose configd stream has died (long uptime, sleep and wake) shows it, so it is always
/// sent. It comes before the HUP, so mDNSResponder then reads the new configuration. Run as root, by doze's script.
#[cfg(feature = "setup")]
pub(crate) const POKE_CONFIGD: &str =
    "printf 'notify State:/Network/PrivateDNS\\n' | /usr/sbin/scutil";

/// The by-hand form of `POKE_CONFIGD` (the line doze's setup scripts run as root), as a person types it.
pub const MANUAL_POKE: &str =
    "printf 'notify State:/Network/PrivateDNS\\n' | sudo /usr/sbin/scutil";

/// Has mDNSResponder read /etc/resolver again, in the same script that wrote or removed a file there (no second
/// prompt), after configd has ([`POKE_CONFIGD`]). Measured on macOS 27: a new file was not listed by `scutil --dns`, nor used, for over two minutes, and a
/// network-change notification did not help; this HUP made it at once. A failure (no such process) is not the script's.
#[cfg(feature = "setup")]
pub(crate) const RELOAD_RESOLVERS: &str = "killall -HUP mDNSResponder 2>/dev/null || true";

/// Drops the system's cached answers after the HUP, so a "no such name" cached for a domain before its route existed
/// is not served on (the negative-cache explanation for a slow new route). Harmless: the caches refill on the next
/// lookup. A failure is not the script's.
#[cfg(feature = "setup")]
pub(crate) const FLUSH_CACHE: &str = "dscacheutil -flushcache 2>/dev/null || true";

/// Where a route file is written before it is moved into /etc/resolver: beside that folder, not in it. configd reads
/// every entry of /etc/resolver but `.` and `..` (configd's `dnsinfo_flatfile.c`, `_dnsinfo_flatfile_add_resolvers`),
/// a dot file included, so a temporary file inside would itself be read, empty, at the folder's change event. Written
/// here and renamed (the same volume: `/private/etc`), the route appears in /etc/resolver whole, in one step.
#[cfg(feature = "setup")]
pub(crate) fn route_tmp(resolver_dir: &Path, domain: &str) -> std::path::PathBuf {
    resolver_dir
        .parent()
        .unwrap_or(resolver_dir)
        .join(format!(".doze-resolver-{domain}.tmp"))
}

/// The domains `scutil --dns` lists a resolver for: what configd has taken up, which is what lookups use. A file in
/// /etc/resolver that is not listed here is not read yet.
pub fn scutil_domains(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let rest = l.trim_start().strip_prefix("domain")?;
            let d = rest.trim_start().strip_prefix(':')?.trim();
            (!d.is_empty()).then(|| d.trim_end_matches('.').to_ascii_lowercase())
        })
        .collect()
}

/// What `scutil --dns` lists now (no privilege); `None` where it cannot be asked.
pub(super) fn listed_domains() -> Option<Vec<String>> {
    super::output("/usr/sbin/scutil", &["--dns"]).map(|t| scutil_domains(&t))
}

/// The time a route file was last written: its write, when it was renamed into place.
pub(super) fn route_written(domain: &str) -> Option<std::time::SystemTime> {
    std::fs::metadata(resolver_dir().join(domain))
        .and_then(|m| m.modified())
        .ok()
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

/// The folder route files are read from: /etc/resolver, or, for a test on this thread, a folder of its own.
fn resolver_dir() -> std::path::PathBuf {
    #[cfg(test)]
    if let Some(dir) = RESOLVER_UNDER.with(|d| d.borrow().clone()) {
        return dir;
    }
    std::path::PathBuf::from(RESOLVER_DIR)
}

#[cfg(test)]
thread_local! {
    static RESOLVER_UNDER: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// For a test on this thread: the folder route files are read from in place of /etc/resolver (`None`: the real one).
#[cfg(all(test, feature = "setup", target_os = "macos"))] // WHY: only the macOS setup tests pretend
pub(crate) fn pretend_resolver_dir(dir: Option<std::path::PathBuf>) {
    RESOLVER_UNDER.with(|d| *d.borrow_mut() = dir);
}

/// A domain's resolver file: ours (points at this resolver), someone else's, or none.
fn route_file(domain: &str) -> (bool, bool) {
    match std::fs::read_to_string(resolver_dir().join(domain)) {
        Ok(text) => (points_here(&text), true),
        Err(_) => (false, false),
    }
}

pub(super) fn domain_routed(domain: &str) -> (bool, String) {
    let file = format!("{RESOLVER_DIR}/{domain}");
    match route_file(domain) {
        (true, _) => (true, format!("{file} → {}", crate::resolver_addr())),
        (false, true) => (
            false,
            format!(
                "{file} is someone else's and points elsewhere; doze leaves it alone — remove it to let doze route \
                 {domain}"
            ),
        ),
        (false, false) => (
            false,
            format!("{file} missing — {domain} will not resolve here"),
        ),
    }
}

pub(super) fn route_foreign(domain: &str) -> bool {
    matches!(route_file(domain), (false, true))
}

/// Whether the keychain trusts a root certificate file as an anchor.
pub(crate) fn root_trusted(cert_file: &Path) -> bool {
    #[cfg(any(test, feature = "fake-store"))]
    if let Some(t) = super::fake::with(|s| s.file_trusted(cert_file)) {
        return t;
    }
    std::process::Command::new("security")
        .args(["verify-cert", "-L", "-l", "-q", "-p", "basic", "-c"])
        .arg(cert_file)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub(super) fn ca_trusted(ca: &Ca) -> (bool, String) {
    if root_trusted(&ca.root_path()) {
        return (
            true,
            format!(
                "trusted in the System keychain · {} · expires {}",
                ca.common_name(),
                ca.expires()
            ),
        );
    }
    (false, format!("not trusted · {}", ca.root_path().display()))
}

pub(super) fn fingerprint_trusted(ca: Option<&Ca>, fp: &str) -> bool {
    if let Some(file) = ca.map(|c| c.previous_path(fp)).filter(|f| f.exists()) {
        return root_trusted(&file);
    }
    doze_roots()
        .iter()
        .any(|have| have.eq_ignore_ascii_case(fp))
}

pub(super) fn doze_roots() -> Vec<String> {
    #[cfg(any(test, feature = "fake-store"))]
    if let Some(held) = super::fake::with(|s| s.held()) {
        return held;
    }
    output(
        "security",
        &[
            "find-certificate",
            "-a",
            "-Z",
            "-c",
            CA_COMMON_NAME,
            SYSTEM_KEYCHAIN,
        ],
    )
    .map(|out| sha256_lines(&out))
    .unwrap_or_default()
}

/// Every doze root the System keychain holds, as PEM, trusted or not (all share one common name, from every doze home
/// on the machine).
pub(super) fn doze_root_pems() -> Vec<String> {
    #[cfg(any(test, feature = "fake-store"))]
    if let Some(certs) = super::fake::with(|s| s.certs.clone()) {
        return certs;
    }
    output(
        "security",
        &[
            "find-certificate",
            "-a",
            "-p",
            "-c",
            CA_COMMON_NAME,
            SYSTEM_KEYCHAIN,
        ],
    )
    .map(|out| {
        crate::bundle::pem_blocks(&out)
            .into_iter()
            .map(str::to_owned)
            .collect()
    })
    .unwrap_or_default()
}

/// Whether macOS trusts a PEM certificate as an anchor.
pub(super) fn pem_trusted(pem: &str) -> bool {
    #[cfg(any(test, feature = "fake-store"))]
    if let Some(t) =
        super::fake::with(|s| super::fake::fingerprint(pem).is_some_and(|fp| s.trusted(&fp)))
    {
        return t;
    }
    anchor_trusted(pem)
}

/// The SHA-256 fingerprints in `security find-certificate -Z` output, lowercase, each once.
// fuzz:parser fuzz_setup
pub fn sha256_lines(out: &str) -> Vec<String> {
    let mut fps: Vec<String> = Vec::new();
    for line in out.lines() {
        if let Some((_, v)) = line.trim().split_once("SHA-256 hash:") {
            let fp = v.trim().to_ascii_lowercase();
            if valid_fingerprint(&fp) && !fps.contains(&fp) {
                fps.push(fp);
            }
        }
    }
    fps
}

/// Apple's curated file of the system roots trusted for TLS (the keychain of system roots holds more, some distrusted),
/// plus any authority an administrator put in the System keychain and trusted: a corporate root. A certificate merely
/// present there, such as the machine's own identities, is not an anchor and is left out, and so is doze's own.
///
/// Empty when the system's own roots cannot be read: corporate anchors alone are not the machine's trust, and a bundle
/// of them would cut its clients off from public https.
pub(super) fn roots_pem() -> String {
    let mut out = std::fs::read_to_string("/etc/ssl/cert.pem")
        .ok()
        .filter(|t| !crate::bundle::pem_blocks(t).is_empty())
        .or_else(|| {
            output(
                "security",
                &[
                    "find-certificate",
                    "-a",
                    "-p",
                    "/System/Library/Keychains/SystemRootCertificates.keychain",
                ],
            )
        })
        .unwrap_or_default();
    if crate::bundle::pem_blocks(&out).is_empty() {
        return String::new();
    }
    if let Some(admin) = output(
        "security",
        &["find-certificate", "-a", "-p", SYSTEM_KEYCHAIN],
    ) {
        for block in crate::bundle::pem_blocks(&admin) {
            if crate::bundle::is_trusted_anchor_candidate(block) && anchor_trusted(block) {
                out.push('\n');
                out.push_str(block);
            }
        }
    }
    out
}

/// Asks the keychain about one PEM certificate, through a file of its own (verify-cert reads files).
fn anchor_trusted(block: &str) -> bool {
    let dir = std::env::temp_dir();
    let file = dir.join(format!(
        "doze-anchor-{}-{}.pem",
        std::process::id(),
        crate::bundle::short_hash(block)
    ));
    if std::fs::write(&file, block).is_err() {
        return false;
    }
    let trusted = root_trusted(&file);
    let _ = std::fs::remove_file(&file);
    trusted
}
