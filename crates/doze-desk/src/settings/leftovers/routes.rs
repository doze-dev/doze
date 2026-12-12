//! The script that removes a route's resolver file. Which routes are doze's and left behind is doze-names' answer
//! ([`doze_names::leftovers`]); this only writes the lines. A domain reaches a privileged script, so only a valid one
//! gets through (doze-names' own test), and it is quoted anyway.

use doze_names::domains::{valid_domain, wildcard};

/// Has configd, then mDNSResponder, read /etc/resolver again (the names crate's `mac_reload`): configd's own watch of
/// the folder can die, and a removed route then lingers until an unrelated network event. The HUP's failure is not
/// the script's.
const RELOAD_RESOLVERS: &str = "printf 'notify State:/Network/PrivateDNS\\n' | /usr/sbin/scutil\nkillall -HUP mDNSResponder 2>/dev/null || true";

/// Whether a domain may reach the script: a domain doze routes (doze-names' rule) as written, never a wildcard.
pub fn routable(d: &str) -> bool {
    valid_domain(d).is_ok() && !wildcard(d) && d == d.trim_end_matches('.').to_ascii_lowercase()
}

/// The script that removes the routes' resolver files: only valid domains, each quoted, then the system told to read
/// the folder again. Empty when no domain is valid.
pub fn route_script(domains: &[String]) -> String {
    let mut lines: Vec<String> = domains
        .iter()
        .filter(|d| routable(d))
        .map(|d| {
            format!(
                "rm -f {}",
                super::super::quote(&format!("/etc/resolver/{d}"))
            )
        })
        .collect();
    if !lines.is_empty() {
        lines.push(RELOAD_RESOLVERS.into());
    }
    lines.join("\n")
}

/// Forgets routes whose files were removed, through doze-names' record: a domain some project may still mean stays.
pub fn forget_routes(home: &std::path::Path, gone: &[String]) -> std::io::Result<()> {
    let routes = doze_names::routes::Routes::open(home);
    for d in gone {
        routes
            .removed(d)
            .map_err(|e| std::io::Error::other(e.to_string()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_valid_domains_reach_the_script() {
        assert!(routable("shop.test"));
        assert!(routable("a-b.dev.acme.com"));
        for bad in [
            "",
            "test",
            "*.shop.test",
            "shop..test",
            "-x.test",
            "x-.test",
            "a b.test",
            "x.test;rm",
            "x/../y.test",
            "Shop.test",
            "shop.test.",
        ] {
            assert!(!routable(bad), "{bad}");
        }
        let s = route_script(&["shop.test".into(), "x;y".into()]);
        assert_eq!(
            s,
            "rm -f '/etc/resolver/shop.test'\nprintf 'notify State:/Network/PrivateDNS\\n' | /usr/sbin/scutil\nkillall -HUP mDNSResponder 2>/dev/null || true"
        );
        assert_eq!(route_script(&["x;y".into()]), "");
    }
}
