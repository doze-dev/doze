//! The lines a trust run adds to its one script, per system: routes for declared domains, and the authority trusted or
//! untrusted. Functions of what they are given (whether a route is someone else's is passed in), so every system's
//! lines are tested on every system.

use super::Os;
use super::linux_units::ROUTES_DROP_IN;
use super::run::{ps_quote, shell_quote};
use crate::ca::Ca;
use crate::ca_roots::Roots;
use crate::trust_store::{
    MAC_FLUSH_CACHE, MAC_POKE_CONFIGD, MAC_RELOAD_RESOLVERS, MAC_RESOLVER_DIR, ROUTE_COMMENT,
    SYSTEM_KEYCHAIN, mac_resolver_port, valid_fingerprint,
};
use crate::{RESOLVER_IFACE, SUFFIX};

/// Whether the system keeps every route in one setting, so each change restates them all (Linux), and the prompt must
/// say so.
pub(crate) fn restates_routes(os: Os) -> bool {
    os == Os::Linux
}

/// Writes a route for each domain in `write` and removes those in `drop`; `keep` is the whole set the machine should
/// hold, which is Linux's concern (one setting). Only doze's own routes are touched: `foreign` says which are not.
/// Domains were validated before they reached a record or a config, and are quoted anyway.
pub(crate) fn routes(
    os: Os,
    keep: &[String],
    write: &[String],
    drop: &[String],
    foreign: &dyn Fn(&str) -> bool,
) -> String {
    let mut lines = Vec::new();
    match os {
        Os::Mac => {
            let port = mac_resolver_port();
            for d in write.iter().filter(|d| !foreign(d)) {
                if lines.is_empty() {
                    lines.push(format!("mkdir -p {MAC_RESOLVER_DIR}"));
                }
                // Spelled with '/', not joined: these are macOS's paths, on whatever system the script is made.
                let etc = MAC_RESOLVER_DIR.rsplit_once('/').map_or("/etc", |(p, _)| p);
                lines.extend(mac_write_route(
                    &format!("{MAC_RESOLVER_DIR}/{d}"),
                    &format!("{etc}/.doze-resolver-{d}.tmp"),
                    &port,
                ));
            }
            let dropping: Vec<&String> = drop.iter().filter(|d| !foreign(d)).collect();
            for d in &dropping {
                lines.push(format!(
                    "rm -f {}",
                    shell_quote(&format!("{MAC_RESOLVER_DIR}/{d}"))
                ));
            }
            // A run stopped between a write and its rename leaves a temporary file: doze's own, by its exact prefix.
            if !dropping.is_empty() {
                lines.push(MAC_STALE_TMP.into());
            }
            // A file written or removed is not read until mDNSResponder is told to (MAC_RELOAD_RESOLVERS says why),
            // and an answer cached before the route existed is dropped after (MAC_FLUSH_CACHE).
            if !lines.is_empty() {
                lines.extend(mac_reload());
            }
        }
        Os::Linux => {
            // The link's list holds the zone and every domain: set now (fails harmlessly when the link is not up) and
            // in a drop-in of the zone unit, so a reboot sets it again.
            let list: Vec<String> = std::iter::once(SUFFIX)
                .chain(keep.iter().map(String::as_str))
                .map(|d| format!("~{d}"))
                .collect();
            let list = list.join(" ");
            let unit = format!(
                "[Service]\nExecStart=-/usr/bin/resolvectl domain {RESOLVER_IFACE} {list}\n"
            );
            let dir = ROUTES_DROP_IN.trim_end_matches("/domains.conf");
            lines.push(format!(
                "resolvectl domain {RESOLVER_IFACE} {list} 2>/dev/null || true"
            ));
            lines.push(format!("mkdir -p {}", shell_quote(dir)));
            lines.push(format!(
                "printf '%s' {} > {}",
                shell_quote(&unit),
                shell_quote(ROUTES_DROP_IN)
            ));
            lines.push("systemctl daemon-reload 2>/dev/null || true".into());
        }
        Os::Windows => {
            let addr = crate::resolver_addr();
            let ip = addr.rsplit_once(':').map_or(addr.as_str(), |(h, _)| h);
            for d in write.iter().filter(|d| !foreign(d)) {
                lines.push(remove_route_rule(d));
                lines.push(format!(
                    "Add-DnsClientNrptRule -Namespace {},{} -NameServers {} -Comment {}",
                    ps_quote(d),
                    ps_quote(&format!(".{d}")),
                    ps_quote(ip),
                    ps_quote(ROUTE_COMMENT)
                ));
            }
            for d in drop.iter().filter(|d| !foreign(d)) {
                lines.push(remove_route_rule(d));
            }
        }
        Os::Other => {}
    }
    lines.join("\n")
}

/// The lines that write one macOS route file whole: to a temporary file beside /etc/resolver, then renamed into it, so
/// configd never finds the file there empty or half-written (`mac_route_tmp` says why not inside it).
/// `dest` and `tmp` are given whole: the trust script spells /etc's paths itself, setup's come from its `Paths`.
pub(crate) fn mac_write_route(dest: &str, tmp: &str, port: &str) -> [String; 2] {
    let tmp = shell_quote(tmp);
    [
        format!("printf 'nameserver 127.0.0.1\\nport {port}\\n' > {tmp}"),
        format!("mv -f {tmp} {}", shell_quote(dest)),
    ]
}

/// The macOS routes a script writes, by domain: each `mv -f` of a temporary route file into place
/// (`mac_write_route`). What the person checks after root's part ran: whether the system has taken each up.
pub fn routes_written(script: &str) -> Vec<String> {
    script
        .lines()
        .filter_map(|l| {
            // `mv -f '<dir>/.doze-resolver-<domain>.tmp' '<dest>'`: the first quoted word is the temporary file.
            let tmp = l.strip_prefix("mv -f '")?.split_once('\'')?.0;
            let name = tmp.rsplit(['/', '\\']).next()?;
            let d = name.strip_prefix(".doze-resolver-")?.strip_suffix(".tmp")?;
            (!d.is_empty()).then(|| d.to_owned())
        })
        .collect()
}

/// Removes temporary route files a stopped run left beside /etc/resolver: doze's own, by their exact prefix and suffix
/// (the glob is the shell's; with none there, `rm -f` is content).
pub(crate) const MAC_STALE_TMP: &str = "rm -f /etc/.doze-resolver-*.tmp";

/// What follows a change to /etc/resolver on macOS, in order: configd told to read it (`MAC_POKE_CONFIGD` says why),
/// mDNSResponder told to read the new configuration, then the caches flushed.
pub(crate) fn mac_reload() -> [String; 3] {
    [
        MAC_POKE_CONFIGD.into(),
        MAC_RELOAD_RESOLVERS.into(),
        MAC_FLUSH_CACHE.into(),
    ]
}

fn remove_route_rule(d: &str) -> String {
    format!(
        "Get-DnsClientNrptRule | Where-Object {{ $_.Comment -eq {} -and $_.Namespace -contains {} }} | ForEach-Object {{ Remove-DnsClientNrptRule -Name $_.Name -Force }}",
        ps_quote(ROUTE_COMMENT),
        ps_quote(&format!(".{d}"))
    )
}

/// Removes every recorded route when the zone itself goes. On Linux the routes are the zone link's and go with it.
pub(crate) fn uninstall_routes(os: Os, recorded: &[String]) -> String {
    if os == Os::Linux {
        return String::new();
    }
    routes(os, &[], &[], recorded, &crate::trust_store::route_foreign)
}

/// A trust change's lines: what runs as root, and what runs as the person before it ([`super::Plan::as_user_before`]:
/// a removal) and after it ([`super::Plan::as_user`]: a trust).
///
/// macOS keeps two things apart here. The certificate goes into the System keychain, which root can write from any
/// script. Its trust is an admin trust setting, which macOS changes only through its own authorization dialog: root in
/// a script started by the app's administrator prompt has no window to show it in, and `security add-trusted-cert -d`
/// fails there with "The authorization was denied since no user interaction was possible" (seen 2026-11-28: the root
/// landed in the keychain untrusted, and every https:// name failed). Run as the person in their login session,
/// `security` asks through macOS's own dialog, from a terminal and from the app alike.
///
/// The order is what a cancelled dialog leaves: a trust is set after root added the certificate (cancelled: the
/// certificate is there, untrusted, and the next run only trusts it); a trust is removed before root deletes the
/// certificate (cancelled: nothing of it was removed).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Lines {
    pub(crate) before: String,
    pub(crate) root: String,
    pub(crate) user: String,
}

impl Lines {
    pub(crate) fn root(root: String) -> Lines {
        Lines {
            root,
            ..Lines::default()
        }
    }
}

/// The SHA-256 of a file's bytes, for a script to check the file is still the one it was planned for.
pub(crate) fn file_sha256(path: &std::path::Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    std::fs::read(path)
        .ok()
        .map(|b| hex::encode(Sha256::digest(&b)))
}

/// A line that stops the script unless the file at `root` still has the bytes it was planned with: the root is trusted
/// by file, and the dialog that asks for it can take a while, so the file a script trusts is the one the prompt named.
/// `shasum` (perl's, on every Mac), else openssl's digest, which prints the same hash first (`-r`).
pub(crate) fn same_file(root: &str, sha: &str) -> String {
    format!(
        "[ \"$({{ if command -v shasum >/dev/null 2>&1; then shasum -a 256 {q}; else /usr/bin/openssl dgst -sha256 -r {q}; fi; }} | cut -d ' ' -f 1)\" = {sha} ] || {{ echo 'doze: {name} changed since it was planned; nothing more was done' >&2; exit 1; }}",
        q = shell_quote(root),
        sha = shell_quote(sha),
        name = root.replace('\'', ""),
    )
}

/// What the dry run says in place of [`same_file`] when the root is not made yet (it is made just before the run, and
/// the run checks its bytes then).
pub(crate) const CHECKED_WHEN_MADE: &str =
    "# the run checks the root's SHA-256 once it is made, before each step that uses it";

/// Trusts the authority for TLS on this machine. macOS: for TLS and basic chaining only, as mkcert does, never for code
/// signing or mail. `in_keychain`: the System keychain holds this root already (a run whose trust dialog was cancelled
/// left it there), so it is not added again (`add-certificates` refuses a duplicate).
pub(crate) fn trust(os: Os, ca: &Ca, in_keychain: bool) -> Lines {
    let sha = file_sha256(&ca.root_path());
    trust_root(os, &ca.root_path(), in_keychain, sha.as_deref())
}

/// Trusts the root certificate file at `root` (one that may not be made yet, for a script shown before it runs: `sha`
/// `None`, and the run plans again once it is made).
pub(crate) fn trust_root(
    os: Os,
    root: &std::path::Path,
    in_keychain: bool,
    sha: Option<&str>,
) -> Lines {
    let root = root.display().to_string();
    match os {
        Os::Mac => {
            let check = match sha {
                Some(sha) => same_file(&root, sha),
                None => CHECKED_WHEN_MADE.to_owned(),
            };
            Lines {
                before: String::new(),
                root: if in_keychain {
                    String::new()
                } else {
                    format!(
                        "{check}\nsecurity add-certificates -k {SYSTEM_KEYCHAIN} {}",
                        shell_quote(&root)
                    )
                },
                // No -k: the certificate is in the System keychain already, and without -k nothing is added anywhere.
                user: format!(
                    "{check}\nsecurity add-trusted-cert -d -r trustRoot -p ssl -p basic {}",
                    shell_quote(&root)
                ),
            }
        }
        Os::Linux => {
            let (path, update) = crate::trust_store::linux_ca_bundle_path();
            Lines::root(format!(
                "cp -f {} {}\n{update}",
                shell_quote(&root),
                shell_quote(path)
            ))
        }
        Os::Windows => Lines::root(format!(
            "certutil.exe -addstore -f Root {}\nif ($LASTEXITCODE) {{ exit $LASTEXITCODE }}",
            ps_quote(&root)
        )),
        Os::Other => Lines::default(),
    }
}

/// Stops trusting the authority's current root. Linux: the bundle file is one for every doze home on the machine, so it
/// goes only while it holds this home's root, current or rotated out (its bytes are a copy of one of them); with no
/// authority to compare, nothing.
pub(crate) fn untrust(os: Os, ca: Option<&Ca>) -> Lines {
    match os {
        Os::Linux => ca.map(linux_untrust).unwrap_or_default(),
        _ => ca
            .map(|c| untrust_root(os, Some(&c.root_path()), &c.fingerprint()))
            .unwrap_or_default(),
    }
}

/// Stops trusting a rotated-out root: by its kept file where the store wants the certificate (macOS's admin trust),
/// and by fingerprint. Linux's bundle holds one doze root at a time, so a rotated-out root went with the rotation.
pub(crate) fn untrust_fingerprint(os: Os, ca: Option<&Ca>, fp: &str) -> Lines {
    if os == Os::Linux {
        return Lines::default();
    }
    let file = ca.map(|c| c.previous_path(fp));
    untrust_root(os, file.as_deref(), fp)
}

/// macOS: a root's admin trust setting removed by its file, as the person, through macOS's dialog. Only while the
/// keychain trusts it (no dialog for nothing), and only "not found" is let pass: a cancelled or refused dialog stops the
/// script, so what comes after it (root deleting the certificate, the files going) does not happen.
pub fn mac_remove_trust(file: &str) -> String {
    let q = shell_quote(file);
    format!(
        "if security verify-cert -L -l -q -p basic -c {q} >/dev/null 2>&1; then\n  \
         said=$(security remove-trusted-cert -d {q} 2>&1) || case \"$said\" in\n    \
         *'could not be found'*) ;;\n    *) printf '%s\\n' \"$said\" >&2; exit 1 ;;\n  esac\nfi"
    )
}

/// Removes one root: (macOS) its admin trust by file as the person, through macOS's dialog, before root deletes the
/// certificate by hash (`delete-certificate -t` touches root's own user trust only, and the root was trusted in the
/// admin store). The file is still there then: the authority's files go after the whole plan. A fingerprint that is not
/// one never reaches a script.
fn untrust_root(os: Os, file: Option<&std::path::Path>, fp: &str) -> Lines {
    let mut lines = Lines::default();
    match os {
        Os::Mac => {
            if valid_fingerprint(fp) {
                lines.root = format!(
                    "security delete-certificate -t -Z {} {SYSTEM_KEYCHAIN} 2>/dev/null || true",
                    shell_quote(fp)
                );
            }
            if let Some(f) = file.filter(|f| f.exists()) {
                lines.before = mac_remove_trust(&f.display().to_string());
            }
        }
        Os::Windows if valid_fingerprint(fp) => {
            lines.root = format!(
                "Get-ChildItem Cert:\\LocalMachine\\Root | Where-Object {{ ([BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($_.RawData)) -replace '-','') -eq {} }} | Remove-Item",
                ps_quote(fp)
            )
        }
        _ => {}
    }
    lines
}

/// Stops trusting every root of a home, by their certificates: no key is needed.
pub(crate) fn untrust_home(os: Os, roots: &Roots) -> Vec<Lines> {
    if os == Os::Linux {
        // Told by the store itself too: a root's own file may be broken or gone.
        let held = crate::trust_store::linux_bundle_of(&roots.fingerprints());
        return vec![untrust_bundle(&roots.files(), held.as_deref())];
    }
    let all = roots.current.iter().chain(&roots.previous);
    all.map(|(file, fp)| untrust_root(os, Some(file), fp))
        .collect()
}

/// Linux: the bundle file removed if it is a copy of one of this home's roots, then the store rebuilt.
///
/// Nothing is ever untrusted by name: every doze root is "doze local CA", from every doze home on the machine, and one
/// home's removal must never untrust another's (until 2026-11-28 a removal with no readable root took every one).
fn linux_untrust(ca: &Ca) -> Lines {
    let mut ours = vec![ca.root_path()];
    ours.extend(ca.previous().iter().map(|fp| ca.previous_path(fp)));
    untrust_bundle(&ours, None)
}

/// `held`: the checksum of the bundle's file when it is known to be a copy of one of them.
fn untrust_bundle(ours: &[std::path::PathBuf], held: Option<&str>) -> Lines {
    let (path, update) = crate::trust_store::linux_ca_bundle_path();
    let bundle = shell_quote(path);
    let mut lines: Vec<String> = ours
        .iter()
        .filter(|f| f.is_file())
        .map(|f| {
            format!(
                "if cmp -s {} {bundle}; then rm -f {bundle}; fi",
                shell_quote(&f.display().to_string())
            )
        })
        .collect();
    lines.extend(held.map(|sum| {
        format!(
            "if [ -f {bundle} ] && [ \"$(sha256sum < {bundle} | cut -d' ' -f1)\" = {} ]; then rm -f {bundle}; fi",
            shell_quote(sum)
        )
    }));
    if lines.is_empty() {
        return Lines::default();
    }
    lines.push(update.to_owned());
    Lines::root(lines.join("\n"))
}
