//! Whether the system's resolver agrees with the zone before a stack's apps start. A name the zone serves can still be
//! "no such name" to the system for a while: macOS keeps a negative answer it got while the stack was down (an older
//! network daemon sent it with no expiry hint, so the system picked its own), and an app that looks the name up at
//! boot then crashes with ENOTFOUND. The zone answers at once; the system's cache is what lags. So a stack coming up
//! asks the system the way an app would (getaddrinfo), says which names it still refuses and why, and waits a bounded
//! time for them, rather than letting the apps find out.
//!
//! Only where the system's answers come from this registry: a live program serving it holds the resolver and the
//! system routes the zone there. Elsewhere (a test's home, a machine not set up) "no such name" is not a stale cache.

use crate::{Registry, SUFFIX};
use std::time::{Duration, Instant, SystemTime};

/// How long a stack waits for the system to stop refusing its names.
pub const BUDGET: Duration = Duration::from_secs(20);
/// How often the system is asked again meanwhile.
pub const EVERY: Duration = Duration::from_millis(250);

/// Whether the system resolves `host` now: its caches, its routes, then the zone's resolver, as an app's lookup goes.
pub fn system_resolves(host: &str) -> bool {
    use std::net::ToSocketAddrs;
    (host, 0u16)
        .to_socket_addrs()
        .is_ok_and(|mut a| a.next().is_some())
}

/// Whether an app on this machine that looks `host` up gets the address this registry has for it: the machine is set up
/// for doze's names, and what answers it answers from here. Waits up to `budget`, for an answer that comes late or a
/// "no such name" that is still cached; not at all where the machine was never set up.
pub fn system_leads_here(reg: &Registry, host: &str, budget: Duration) -> bool {
    if !crate::trust_store::domain_routed(SUFFIX).0 {
        return false;
    }
    let Some(at) = reg.resolve(host) else {
        return false;
    };
    let since = Instant::now();
    loop {
        let found = std::net::ToSocketAddrs::to_socket_addrs(&(host, 0));
        if found.is_ok_and(|mut all| all.any(|a| a.ip() == std::net::IpAddr::from(at))) {
            return true;
        }
        if since.elapsed() >= budget {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether the system asks this registry's zone: a live program serving the registry holds the resolver, and the
/// system routes the zone to it.
pub fn system_asks_here(reg: &Registry) -> bool {
    reg.resolver_holder()
        .is_some_and(|h| u32::try_from(h.pid).is_ok_and(doze_os::process::alive))
        && crate::trust_store::domain_routed(SUFFIX).0
}

/// Waits, up to `budget`, until `resolves` says yes for every host, asking every `every`. Says once which names the
/// system still refuses, and once how it ended. Returns the hosts it never resolved.
///
/// `kick` is asked once, as soon as a name is refused, to have the system drop what it cached (macOS: doze's repair
/// helper reloads mDNSResponder and flushes the caches, `crate::fixd`); what it says is logged. It answers `None`
/// when there is nothing to say (no helper, or under a test).
pub fn wait_resolved(
    hosts: &[String],
    (budget, every): (Duration, Duration),
    resolves: &dyn Fn(&str) -> bool,
    kick: &dyn Fn(&[String]) -> Option<String>,
    log: &dyn Fn(String),
) -> Vec<String> {
    let start = Instant::now();
    let mut left: Vec<String> = hosts.iter().filter(|h| !resolves(h)).cloned().collect();
    if left.is_empty() {
        return left;
    }
    log(format!(
        "names: the system still says {} {} not exist: an answer it cached while the stack was down; waiting up to \
         {}s for it to clear before starting apps{}",
        left.join(", "),
        if left.len() == 1 { "does" } else { "do" },
        budget.as_secs(),
        FLUSH_HINT
    ));
    if let Some(said) = kick(&left) {
        log(format!("names: {said}"));
    }
    while !left.is_empty() && start.elapsed() < budget {
        std::thread::sleep(every);
        left.retain(|h| !resolves(h));
    }
    if left.is_empty() {
        log(format!(
            "names: the system resolves them now (after {:.1}s)",
            start.elapsed().as_secs_f32()
        ));
    } else {
        log(format!(
            "names: the system still refuses {} after {}s; apps that look them up may fail to connect{}",
            left.join(", "),
            budget.as_secs(),
            FLUSH_HINT
        ));
    }
    left
}

/// The declared domains (`dev.acme.com`; a wildcard has no name of its own to ask for) a live stack serves now:
/// once their route is in place, the system should answer them at once. A domain no live stack serves goes to the
/// internet's answer meanwhile ([`crate::upstream`]), which may rightly be "no such name", so it is not waited for.
pub fn served_domains(reg: &Registry, domains: &[String]) -> Vec<String> {
    domains
        .iter()
        .filter(|d| !crate::domains::wildcard(d) && reg.resolve(d).is_some())
        .cloned()
        .collect()
}

/// After a run that wrote routes: waits, up to `budget`, until the system resolves each of `hosts` (the routed domains
/// a live stack serves, [`served_domains`]), and says how each ended. A route the system has not read yet looks
/// exactly like this: the file is there, and the name still goes to the internet.
///
/// The time said is from the route's write (`written`: the file's own time, [`crate::trust_store::route_written`]),
/// which is when macOS could first have read it; where that is not known, from the start of this wait, and the line
/// says which. (It used to count from the wait's start alone and call that the write, which hid the time a trust
/// dialog took.)
///
/// Returns the lines to say and the hosts the system still does not resolve.
pub fn wait_routed(
    hosts: &[String],
    (budget, every): (Duration, Duration),
    resolves: &dyn Fn(&str) -> bool,
    written: &dyn Fn(&str) -> Option<SystemTime>,
) -> (Vec<String>, Vec<String>) {
    let start = Instant::now();
    let since = |h: &str| match written(h).and_then(|t| SystemTime::now().duration_since(t).ok()) {
        Some(d) => format!("{:.1}s after its route was written", d.as_secs_f32()),
        None => format!(
            "{:.1}s after doze began to check; when the route was written is not known",
            start.elapsed().as_secs_f32()
        ),
    };
    let mut lines = Vec::new();
    let mut left: Vec<String> = hosts.to_vec();
    loop {
        left.retain(|h| {
            let yes = resolves(h);
            if yes {
                lines.push(format!("✓ the system resolves {h} ({})", since(h)));
            }
            !yes
        });
        if left.is_empty() || start.elapsed() >= budget {
            break;
        }
        std::thread::sleep(every);
    }
    for h in &left {
        lines.push(format!(
            "✗ the system does not resolve {h} yet ({}){ROUTE_HINT}",
            since(h)
        ));
    }
    (lines, left)
}

/// How long a new route may go unlisted by the system's resolver configuration before doze asks for a reload.
pub const LISTED_BUDGET: Duration = Duration::from_millis(1500);

/// Waits, up to `budget`, until `listed` (macOS: [`crate::trust_store::listed_domains`]) names every one of
/// `domains`; returns those it never named. A listing that cannot be read names none, and nothing is waited for: there
/// is nothing to judge by.
pub fn wait_listed(
    domains: &[String],
    (budget, every): (Duration, Duration),
    listed: &dyn Fn() -> Option<Vec<String>>,
) -> Vec<String> {
    let start = Instant::now();
    let mut left: Vec<String> = domains.to_vec();
    loop {
        let Some(now) = listed() else {
            return Vec::new();
        };
        left.retain(|d| !now.iter().any(|l| l.eq_ignore_ascii_case(d)));
        if left.is_empty() || start.elapsed() >= budget {
            return left;
        }
        std::thread::sleep(every);
    }
}

/// What a person reads when the system has not taken up new routes and doze could not have it reload: what is
/// missing, and the one command that fixes it.
pub fn unlisted_line(domains: &[String]) -> String {
    format!(
        "✗ macOS has not taken up the route for {} yet (scutil --dns does not list it, so lookups still go to the \
         internet); one command has it read /etc/resolver now: {MANUAL_RELOAD}",
        domains.join(", ")
    )
}

/// The by-hand reload, as a person types it.
pub const MANUAL_RELOAD: &str = crate::trust_store::MANUAL_POKE;

/// What to look at when the system has not read a route yet, where there is a way.
const ROUTE_HINT: &str = if cfg!(target_os = "macos") {
    ": scutil --dns should list its resolver file; printf 'notify State:/Network/PrivateDNS\\n' | sudo /usr/sbin/scutil has the system read it"
} else {
    ""
};

/// How a person clears the system's cache at once, where there is a way.
const FLUSH_HINT: &str = if cfg!(target_os = "macos") {
    " (sudo killall -HUP mDNSResponder clears it at once)"
} else {
    ""
};

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn says_nothing_and_waits_for_nothing_when_every_name_resolves() {
        let said = Mutex::new(Vec::new());
        let left = wait_resolved(
            &["api.shop.doze".into()],
            (Duration::from_secs(5), Duration::from_millis(1)),
            &|_| true,
            &|_| panic!("nothing refused, nothing kicked"),
            &|l| said.lock().unwrap().push(l),
        );
        assert!(left.is_empty());
        assert!(said.lock().unwrap().is_empty());
    }

    #[test]
    fn a_stale_negative_answer_is_named_and_waited_out() {
        let asked = AtomicUsize::new(0);
        let said = Mutex::new(Vec::new());
        let kicked = Mutex::new(Vec::new());
        // The system refuses db.shop.doze for its first three asks, then answers.
        let resolves = |h: &str| h != "db.shop.doze" || asked.fetch_add(1, Ordering::SeqCst) >= 3;
        let left = wait_resolved(
            &["api.shop.doze".into(), "db.shop.doze".into()],
            (Duration::from_secs(5), Duration::from_millis(1)),
            &resolves,
            &|refused| {
                kicked.lock().unwrap().push(refused.to_vec());
                Some("doze's repair helper had macOS reload its DNS settings".into())
            },
            &|l| said.lock().unwrap().push(l),
        );
        assert!(left.is_empty());
        assert_eq!(
            *kicked.lock().unwrap(),
            vec![vec!["db.shop.doze".to_string()]],
            "kicked once, for the refused"
        );
        let said = said.lock().unwrap();
        assert_eq!(said.len(), 3, "{said:?}");
        assert!(
            said[1].starts_with("names: doze's repair helper"),
            "{said:?}"
        );
        assert!(
            said[0].contains("db.shop.doze does not exist") && !said[0].contains("api.shop.doze"),
            "{said:?}"
        );
        assert!(said[2].contains("resolves them now"), "{said:?}");
    }

    #[test]
    fn gives_up_after_the_budget_and_says_so() {
        let said = Mutex::new(Vec::new());
        let left = wait_resolved(
            &["db.shop.doze".into()],
            (Duration::from_millis(20), Duration::from_millis(5)),
            &|_| false,
            &|_| None,
            &|l| said.lock().unwrap().push(l),
        );
        assert_eq!(left, vec!["db.shop.doze".to_string()]);
        assert!(said.lock().unwrap()[1].contains("still refuses db.shop.doze"));
    }

    #[test]
    fn a_routed_domain_is_waited_for_until_the_system_reads_its_route() {
        let asked = AtomicUsize::new(0);
        // The system reads the new route on its third ask for dev.acme.com; api.acme.com never resolves.
        let resolves = |h: &str| h == "dev.acme.com" && asked.fetch_add(1, Ordering::SeqCst) >= 2;
        let (lines, left) = wait_routed(
            &["dev.acme.com".into(), "api.acme.com".into()],
            (Duration::from_millis(30), Duration::from_millis(1)),
            &resolves,
            &|h| (h == "dev.acme.com").then(|| SystemTime::now() - Duration::from_secs(20)),
        );
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(left, vec!["api.acme.com".to_string()]);
        assert!(
            lines[0].starts_with("✓ the system resolves dev.acme.com (20.")
                && lines[0].contains("s after its route was written)"),
            "the time is the write's, not the wait's: {lines:?}"
        );
        assert!(
            lines[1].starts_with("✗ the system does not resolve api.acme.com yet (0.")
                && lines[1].contains("when the route was written is not known"),
            "{lines:?}"
        );
        assert!(
            wait_routed(&[], (Duration::from_secs(5), EVERY), &|_| false, &|_| None)
                .0
                .is_empty()
        );
    }

    #[test]
    fn a_new_route_is_waited_for_until_the_listing_names_it() {
        let asked = AtomicUsize::new(0);
        // configd lists dev.acme.com from its third look on, api.acme.com never.
        let listed = || {
            let n = asked.fetch_add(1, Ordering::SeqCst);
            Some(if n >= 2 {
                vec!["doze".into(), "DEV.acme.com".into()]
            } else {
                vec!["doze".into()]
            })
        };
        let left = wait_listed(
            &["dev.acme.com".into(), "api.acme.com".into()],
            (Duration::from_millis(30), Duration::from_millis(1)),
            &listed,
        );
        assert_eq!(left, vec!["api.acme.com".to_string()]);
        assert!(asked.load(Ordering::SeqCst) >= 3);
        // Nothing to judge by: nothing is waited for, nothing called missing.
        assert!(
            wait_listed(
                &["dev.acme.com".into()],
                (Duration::from_secs(5), EVERY),
                &|| None
            )
            .is_empty()
        );
        // Listed at once: one look.
        let once = AtomicUsize::new(0);
        let left = wait_listed(
            &["dev.acme.com".into()],
            (Duration::from_secs(5), EVERY),
            &|| {
                once.fetch_add(1, Ordering::SeqCst);
                Some(vec!["dev.acme.com".into()])
            },
        );
        assert!(left.is_empty());
        assert_eq!(once.load(Ordering::SeqCst), 1);
        let line = unlisted_line(&["api.acme.com".into()]);
        assert!(
            line.contains("api.acme.com") && line.ends_with(MANUAL_RELOAD),
            "{line}"
        );
    }

    #[test]
    fn scutil_listing_is_read_for_its_domains_only() {
        let text = "DNS configuration\n\nresolver #1\n  search domain[0] : lan\n  nameserver[0] : 192.168.1.1\n\n\
                    resolver #2\n  domain   : doze\n  nameserver[0] : 127.0.0.1\n  port     : 53535\n\n\
                    resolver #3\n  domain   : Dev.Acme.com.\n  port : 53535\n";
        assert_eq!(
            crate::trust_store::scutil_domains(text),
            vec!["doze".to_string(), "dev.acme.com".to_string()]
        );
        assert!(crate::trust_store::scutil_domains("").is_empty());
    }

    #[test]
    fn only_domains_a_live_stack_serves_are_waited_for() {
        let home = std::env::temp_dir().join(format!("dz-settle-served-{}", std::process::id()));
        let reg = Registry::open(&home, "test");
        let none = served_domains(&reg, &["dev.acme.com".into(), "*.acme.com".into()]);
        assert!(none.is_empty(), "{none:?}");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_name_the_system_does_not_have_from_here_leads_nowhere() {
        let home = std::env::temp_dir().join(format!("dz-leads-{}", std::process::id()));
        let reg = Registry::open(&home, "test");
        assert!(!system_leads_here(&reg, "nobody.dz-leads.doze", BUDGET));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_registry_nobody_serves_is_not_asked_by_the_system() {
        let home = std::env::temp_dir().join(format!("dz-settle-{}", std::process::id()));
        let reg = Registry::open(&home, "test");
        assert!(!system_asks_here(&reg));
        let _ = std::fs::remove_dir_all(&home);
    }
}
