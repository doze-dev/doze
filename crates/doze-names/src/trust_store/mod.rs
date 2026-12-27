//! What the machine trusts and routes, asked without privilege: whether a domain is routed to the resolver, whether the
//! doze authority is trusted, which doze roots a store holds, and the system's own roots (for the bundle). The scripts
//! that change any of it are setup's (feature `setup`); these questions are asked by every surface that reports, and
//! by the CA's rotation, so they are here.
//!
//! One file per system, chosen at run time by `target_os` (as `pool.rs` chooses the address block). Each answers by
//! asking the system's own tool, the way the system itself decides: `security verify-cert` on macOS (a root can be in
//! the keychain and not trusted), `resolvectl` on Linux, PowerShell on Windows.

#[cfg(any(test, feature = "fake-store"))]
pub mod fake;
mod linux;
mod mac;
mod windows;

/// Whether a test's stand-in keychain answers on this thread (`fake`): it is macOS's, on every system.
pub(crate) fn faked() -> bool {
    #[cfg(any(test, feature = "fake-store"))]
    {
        fake::active()
    }
    #[cfg(not(any(test, feature = "fake-store")))]
    {
        false
    }
}

/// macOS's questions: on a Mac, or wherever a stand-in keychain answers.
fn mac_store() -> bool {
    cfg!(target_os = "macos") || faked()
}

use crate::ca::Ca;

/// The common name every doze authority's starts with, how stores list it.
pub const CA_COMMON_NAME: &str = "doze local CA";

/// Whether `domain` is routed to the doze resolver, and a line saying how (or why not).
pub fn domain_routed(domain: &str) -> (bool, String) {
    if cfg!(target_os = "macos") {
        mac::domain_routed(domain)
    } else if cfg!(target_os = "linux") {
        linux::domain_routed(domain)
    } else if cfg!(target_os = "windows") {
        windows::domain_routed(domain)
    } else {
        (false, format!("{domain}: not on this system"))
    }
}

/// The domains the system's resolver configuration lists now (macOS: `scutil --dns`, what configd has taken up from
/// /etc/resolver); `None` where there is no such listing or it cannot be read.
pub fn listed_domains() -> Option<Vec<String>> {
    if cfg!(target_os = "macos") {
        mac::listed_domains()
    } else {
        None
    }
}

/// When `domain`'s route was written, where a route is a file (macOS); `None` elsewhere or when there is none.
pub fn route_written(domain: &str) -> Option<std::time::SystemTime> {
    if cfg!(target_os = "macos") {
        mac::route_written(domain)
    } else {
        None
    }
}

pub use mac::{MANUAL_POKE, scutil_domains};

/// Whether something that is not doze routes `domain`: it is never written over or removed.
pub fn route_foreign(domain: &str) -> bool {
    if cfg!(target_os = "macos") {
        mac::route_foreign(domain)
    } else if cfg!(target_os = "windows") {
        windows::route_foreign(domain)
    } else {
        // Linux: a route is doze's own setting on doze's own link, so nothing there is anyone else's.
        false
    }
}

/// Whether the authority is trusted for TLS on this machine, and a line saying where.
pub fn ca_trusted(ca: &Ca) -> (bool, String) {
    if mac_store() {
        mac::ca_trusted(ca)
    } else if cfg!(target_os = "linux") {
        linux::ca_trusted(ca)
    } else if cfg!(target_os = "windows") {
        windows::ca_trusted(ca)
    } else {
        (false, "no trust store on this system".into())
    }
}

/// Whether the authority is trusted, asked again for up to `wait`: macOS answers for a trust setting just made a
/// moment late (measured 2026-11-28 on macOS 27: `verify-cert` failed 8 ms after `add-trusted-cert` returned and
/// passed 330 ms after), so a check made at once can call a trust that took "not in place".
pub fn settle_trusted(ca: &Ca, wait: std::time::Duration) -> bool {
    let polls = u32::try_from(wait.as_millis() / SETTLE_POLL.as_millis()).unwrap_or(u32::MAX);
    settle_polls(
        || ca_trusted(ca).0,
        polls,
        || std::thread::sleep(SETTLE_POLL),
    )
}

/// How often [`settle_trusted`] asks again.
pub const SETTLE_POLL: std::time::Duration = std::time::Duration::from_millis(100);

/// Asks `trusted` once, then up to `polls` more times with a `pause` before each: whether it ever said yes.
pub fn settle_polls(
    mut trusted: impl FnMut() -> bool,
    polls: u32,
    mut pause: impl FnMut(),
) -> bool {
    if trusted() {
        return true;
    }
    for _ in 0..polls {
        pause();
        if trusted() {
            return true;
        }
    }
    false
}

/// Whether a rotated-out root (by SHA-256 fingerprint) is still trusted: by evaluation when its file was kept, else by
/// its presence in the store.
pub fn fingerprint_trusted(ca: Option<&Ca>, fp: &str) -> bool {
    if !valid_fingerprint(fp) {
        return false;
    }
    if mac_store() {
        mac::fingerprint_trusted(ca, fp)
    } else if cfg!(target_os = "windows") {
        windows::fingerprint_trusted(fp)
    } else {
        // Linux: the bundle holds one doze root at a time (cp -f), so a rotated-out root is gone with the rotation.
        false
    }
}

/// The SHA-256 fingerprints of every doze authority the machine's store holds, trusted or not, from every doze home on
/// the machine (all share one name): for telling whether this home's root is in the store already, never a list of
/// roots to remove or rotate out.
pub fn trusted_doze_roots() -> Vec<String> {
    #[cfg(test)]
    if let Some(held) = STORE_HOLDS.with(|s| s.borrow().clone()) {
        return held;
    }
    if mac_store() {
        mac::doze_roots()
    } else if cfg!(target_os = "windows") {
        windows::doze_roots()
    } else {
        Vec::new()
    }
}

#[cfg(test)]
thread_local! {
    static STORE_HOLDS: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(all(test, feature = "setup", target_os = "macos"))]
pub(crate) use mac::pretend_resolver_dir;

/// For a test on this thread: what [`trusted_doze_roots`] answers in place of the machine's store (`None`: the store).
#[cfg(all(test, feature = "setup"))] // WHY: only the setup tests (trust_homes_tests) pretend; a netd-only build has none
pub(crate) fn pretend_store_holds(fps: Option<Vec<String>>) {
    STORE_HOLDS.with(|s| *s.borrow_mut() = fps);
}

/// Whether the machine trusts the root whose certificate is `file` and whose fingerprint is `fp`; the file may be gone, or
/// broken.
pub(crate) fn root_trusted(file: &std::path::Path, fp: &str) -> bool {
    if mac_store() {
        return match is_file_of(file, fp) {
            true => mac::root_trusted(file),
            false => mac::fingerprint_trusted(None, fp),
        };
    }
    if cfg!(target_os = "windows") {
        return windows::fingerprint_trusted(fp);
    }
    // Linux: the bundle's file is a copy of the root it trusts.
    is_file_of(std::path::Path::new(linux::ca_bundle_path().0), fp)
}

/// Whether the machine's store holds a root with the fingerprint `fp` that doze made, trusted or not; `None` when the store
/// cannot be asked. Windows goes by the name; on Linux the store is one file, the copy of the root it trusts.
pub(crate) fn holds_doze_made(fp: &str) -> Option<bool> {
    let of_doze = |pem: &str| {
        let cert = <x509_cert::Certificate as x509_cert::der::DecodePem>::from_pem(pem.as_bytes());
        pem_fingerprint(pem).is_some_and(|of| of.eq_ignore_ascii_case(fp))
            && cert.is_ok_and(|c| doze_made(&c))
    };
    if mac_store() {
        return mac::told_root_pems().map(|all| all.iter().any(|pem| of_doze(pem)));
    }
    if cfg!(target_os = "windows") {
        let held = windows::told_doze_roots()?;
        return Some(held.iter().any(|have| have.eq_ignore_ascii_case(fp)));
    }
    match std::fs::read(linux::ca_bundle_path().0) {
        Ok(pem) => Some(of_doze(&String::from_utf8_lossy(&pem))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

/// Linux: the checksum of the bundle's file when it is a copy of one of the roots `fps`, however that root's own file is.
#[cfg(feature = "setup")]
pub(crate) fn linux_bundle_of(fps: &[String]) -> Option<String> {
    use sha2::Digest as _;
    let pem = std::fs::read(linux::ca_bundle_path().0).ok()?;
    let of = pem_fingerprint(&String::from_utf8_lossy(&pem))?;
    fps.contains(&of)
        .then(|| hex::encode(sha2::Sha256::digest(&pem)))
}

/// Whether `file` holds the certificate with the fingerprint `fp`.
fn is_file_of(file: &std::path::Path, fp: &str) -> bool {
    let pem = std::fs::read(file).unwrap_or_default();
    pem_fingerprint(&String::from_utf8_lossy(&pem)).is_some_and(|of| of.eq_ignore_ascii_case(fp))
}

/// The roots the machine trusts for TLS, as PEM, when the system has a way to say (macOS: Apple's curated file plus
/// any authority an administrator trusted); empty where the distribution's bundle file is the answer.
pub(crate) fn platform_roots_pem() -> String {
    if cfg!(target_os = "macos") {
        mac::roots_pem()
    } else {
        String::new()
    }
}

/// A SHA-256 in hex: the only thing from a file or a tool's output that may reach a script or a store lookup.
pub fn valid_fingerprint(fp: &str) -> bool {
    fp.len() == 64 && fp.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The SHA-256 of a PEM certificate's DER, lowercase hex: how trust stores name it.
pub fn pem_fingerprint(pem: &str) -> Option<String> {
    use sha2::Digest as _;
    crate::ca::cert_der_from_pem(pem).map(|der| hex::encode(sha2::Sha256::digest(der)))
}

/// A doze root macOS trusts that no doze home here stands for (`live`: every home's [`crate::ca::home_fingerprints`]):
/// its key went with a home that is gone, so nothing here will ever use it, and while it is trusted anyone who has that
/// key can sign any name for this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Orphan {
    pub fingerprint: String,
    /// Its common name, which says the machine and the day it was made (`doze local CA · <host> · <date>`).
    pub common_name: String,
    /// When it became valid, to the minute ([`crate::ca::valid_from`]): what tells two of one day apart.
    pub valid_from: String,
    pub pem: String,
}

/// Whether a certificate is one doze made: a self-issued authority whose common name starts with doze's. Only these
/// are ever offered for removal; a certificate that only borrows the name is never touched.
pub fn doze_made(cert: &x509_cert::Certificate) -> bool {
    use x509_cert::ext::pkix::BasicConstraints;
    let tbs = cert.tbs_certificate();
    let ca = matches!(tbs.get_extension::<BasicConstraints>(), Ok(Some((_, bc))) if bc.ca);
    ca && tbs.subject() == tbs.issuer()
        && crate::bundle::common_name(cert).is_some_and(|cn| cn.starts_with(CA_COMMON_NAME))
}

/// The trusted doze roots in the System keychain that no live home stands for, each once (macOS; none elsewhere).
pub fn orphaned_roots(live: &[String]) -> Vec<Orphan> {
    survey(live).0
}

/// The System keychain's certificates listed under doze's name that doze did not make ([`doze_made`]), by fingerprint:
/// what `doze trust --forget` refuses.
pub fn lookalike_roots() -> Vec<String> {
    survey(&[]).1
}

/// The leftovers among the keychain's doze-named roots, and the fingerprints of those doze did not make.
fn survey(live: &[String]) -> (Vec<Orphan>, Vec<String>) {
    let (mut out, mut lookalikes): (Vec<Orphan>, Vec<String>) = (Vec::new(), Vec::new());
    if !mac_store() {
        return (out, lookalikes);
    }
    for pem in mac::doze_root_pems() {
        let Some(fp) = pem_fingerprint(&pem) else {
            continue;
        };
        let Ok(cert) =
            <x509_cert::Certificate as x509_cert::der::DecodePem>::from_pem(pem.as_bytes())
        else {
            continue;
        };
        if !doze_made(&cert) {
            if !lookalikes.contains(&fp) {
                lookalikes.push(fp);
            }
            continue;
        }
        if live.iter().any(|l| l.eq_ignore_ascii_case(&fp))
            || out.iter().any(|o| o.fingerprint == fp)
        {
            continue;
        }
        if mac::pem_trusted(&pem) {
            out.push(Orphan {
                fingerprint: fp,
                common_name: crate::bundle::common_name(&cert).unwrap_or_default(),
                valid_from: crate::ca::valid_from(&cert),
                pem,
            });
        }
    }
    (out, lookalikes)
}

/// A program's standard output when it succeeded.
pub(crate) fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(program)
        .args(args)
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Whether a route file's text points at this zone's resolver: doze's route, where a route is a file.
#[cfg(feature = "serve")]
pub(crate) use crate::here::points_here;

#[cfg(feature = "setup")]
pub(crate) use crate::here::resolver_port as mac_resolver_port;
#[cfg(feature = "setup")]
pub(crate) use linux::ca_bundle_path as linux_ca_bundle_path;
#[cfg(feature = "setup")]
pub(crate) use mac::{
    FLUSH_CACHE as MAC_FLUSH_CACHE, POKE_CONFIGD as MAC_POKE_CONFIGD,
    RELOAD_RESOLVERS as MAC_RELOAD_RESOLVERS, RESOLVER_DIR as MAC_RESOLVER_DIR, SYSTEM_KEYCHAIN,
    route_tmp as mac_route_tmp,
};
#[cfg(feature = "setup")]
pub(crate) use windows::{ROUTE_COMMENT, rules as machine_nrpt_rules};

/// The parsers, for the fuzz target (crate `fuzzing`); not an API.
#[doc(hidden)]
pub use linux::link_domains;
#[doc(hidden)]
pub use mac::sha256_lines;
#[doc(hidden)]
pub use windows::{Rule as NrptRule, fields as nrpt_rules};
