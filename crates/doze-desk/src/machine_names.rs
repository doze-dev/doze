//! What the app reads of the machine's names, read-only: whether a stack's own domains are set up here (Go
//! `setupFor` over doze-names' `TrustStatus`: a resolver route each, and the doze authority trusted).
//!
//! Nothing here writes: the resolver files and the keychain are asked, never changed. (A URL is doze-names' `Peek`,
//! which the daemon puts in each instance's view; nothing here builds one.) Setting up is `doze trust`, which the page offers to copy.

use std::path::Path;

use crate::view::StackView;

/// One part of a domain's setup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub name: String,
    pub done: bool,
    pub detail: String,
}

/// The domains a stack declares (Go `view.Domains`).
#[must_use]
pub fn domains(st: &StackView) -> Vec<String> {
    st.instances
        .iter()
        .flat_map(|v| v.domains.iter().cloned())
        .collect()
}

/// Domains folded onto what their wildcards are under, without repeats, sorted (doze-names `RouteDomains`).
#[must_use]
pub fn route_domains(domains: &[String]) -> Vec<String> {
    let mut v: Vec<String> = domains
        .iter()
        .map(|d| {
            let d = d.trim().trim_end_matches('.').to_lowercase();
            d.strip_prefix("*.").map(str::to_owned).unwrap_or(d)
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

/// The resolver doze serves the zone on (`DOZE_ZONE_RESOLVER`, else 127.0.0.1:5323).
fn resolver_addr() -> String {
    std::env::var("DOZE_ZONE_RESOLVER")
        .ok()
        .map(|a| a.trim().to_owned())
        .filter(|a| !a.is_empty())
        .unwrap_or_else(|| "127.0.0.1:5323".to_owned())
}

/// Whether `/etc/resolver/<domain>` sends the domain to doze's resolver (read, never written).
fn routed(domain: &str) -> (bool, String) {
    let file = format!("/etc/resolver/{domain}");
    let addr = resolver_addr();
    let port = addr.rsplit_once(':').map_or("5323", |(_, p)| p);
    match std::fs::read_to_string(&file) {
        Ok(s) if s.contains("127.0.0.1") && s.contains(port) => (true, format!("{file} → {addr}")),
        Ok(_) => (
            false,
            format!(
                "{file} is someone else's and points elsewhere; doze leaves it alone — remove it to let doze route {domain}"
            ),
        ),
        Err(_) => (
            false,
            format!("{file} missing — {domain} will not resolve here"),
        ),
    }
}

/// Whether the doze authority under `home` is trusted here (`security verify-cert`, which asks and changes nothing);
/// `None` when there is no authority yet.
fn ca_trusted(home: &Path) -> Option<(bool, String)> {
    let root = home.join("ca").join("root.crt");
    if !root.is_file() {
        return None;
    }
    let trusted = cfg!(target_os = "macos")
        && std::process::Command::new("security")
            .args(["verify-cert", "-L", "-l", "-q", "-p", "basic", "-c"])
            .arg(&root)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
    Some(if trusted {
        (true, "trusted in the System keychain".to_owned())
    } else {
        (false, format!("not trusted · {}", root.display()))
    })
}

/// What the domains need here, step by step (doze-names `TrustStatus`, without the rotated-out authorities).
#[must_use]
pub fn trust_status(domains: &[String], home: &Path) -> Vec<Step> {
    let mut out: Vec<Step> = route_domains(domains)
        .into_iter()
        .map(|d| {
            let (done, detail) = routed(&d);
            Step {
                name: format!("route {d}"),
                done,
                detail,
            }
        })
        .collect();
    if let Some((done, detail)) = ca_trusted(home) {
        out.push(Step {
            name: "certificate authority".into(),
            done,
            detail,
        });
    }
    out
}

/// The stack page's setup banner (Go `view.Setup`): what is not reachable here yet, what is missing, and the command.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct Setup {
    pub text: String,
    pub detail: String,
    pub command: String,
    /// The app can ask for the password here, so it offers Set up the machine (Go `Prompt`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub prompt: bool,
}

/// The banner for a stack whose domains are not all set up here; `None` when it declares none or all is in place.
/// (Go `setupFor`.)
#[must_use]
pub fn setup_of(domains: &[String], steps: &[Step]) -> Option<Setup> {
    if domains.is_empty() {
        return None;
    }
    let missing: Vec<&str> = steps
        .iter()
        .filter(|s| !s.done)
        .map(|s| s.name.as_str())
        .collect();
    if missing.is_empty() {
        return None;
    }
    let routes = route_domains(domains);
    let text = match routes.as_slice() {
        [one] => format!("{one} is not reachable here yet"),
        many => format!("{} are not reachable here yet", many.join(", ")),
    };
    Some(Setup {
        text,
        detail: format!("missing: {} · one admin prompt", missing.join(", ")),
        command: "doze trust".into(),
        prompt: false,
    })
}

#[cfg(test)]
mod tests {
    use super::{Step, route_domains, setup_of};

    #[test]
    fn the_setup_banner_names_the_routes_and_what_is_missing() {
        let d = vec!["*.dev.acme.com".to_owned(), "dev.acme.com".to_owned()];
        assert_eq!(route_domains(&d), vec!["dev.acme.com".to_owned()]);
        let steps = vec![
            Step {
                name: "route dev.acme.com".into(),
                done: false,
                detail: String::new(),
            },
            Step {
                name: "certificate authority".into(),
                done: true,
                detail: String::new(),
            },
        ];
        let s = setup_of(&d, &steps).unwrap_or_default();
        assert_eq!(s.text, "dev.acme.com is not reachable here yet");
        assert_eq!(s.detail, "missing: route dev.acme.com · one admin prompt");
        assert_eq!(s.command, "doze trust");
        assert_eq!(setup_of(&[], &steps), None);
    }
}
