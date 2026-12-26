//! A stack's own domains (`domains = ["dev.acme.com"]` on an app): routed to doze's resolver, served over https by an
//! authority this machine trusts, and stale routes nobody declares any more (Go doctor's `domains: …` lines, and what
//! `doze trust` sets up).
//!
//! Where the domains come from: the routes record (`routes.json`, shared with Go) keeps, for each domain, the project
//! folders whose daemon declared it when the stack last came up. Until the Rust core reads doze.hcl itself (the core
//! plan's H3), that record is the stack's list, and the report says so. A stack that never came up has none yet.

use crate::{Check, FIX_DOMAINS, FIX_ROTATE, Machine, State};
use doze_names::Registry;
use doze_names::ca::{Ca, ca_dir};
use doze_names::routes::Routes;
use doze_names::setup::trust::{TrustRequest, trust_status};
use doze_order::Order;
use std::path::Path;

/// Where a stack's list of domains was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The routes record: what the stack's daemon declared when it last came up.
    Recorded,
}

/// One stack's domains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackDomains {
    /// The project folder, absolute with links resolved: the record keys projects by it (Go `projectDirOf`).
    pub dir: String,
    /// The route domains (a wildcard is folded onto the name under it).
    pub domains: Vec<String>,
    pub source: Source,
}

impl StackDomains {
    /// What the record under `home` holds for the project in `dir`.
    pub fn recorded(home: &Path, dir: &Path) -> StackDomains {
        let dir = key(dir);
        let routes = Routes::open(home);
        let domains = routes
            .recorded()
            .into_iter()
            .filter(|d| routes.claimants(d).contains(&dir))
            .collect();
        StackDomains {
            dir,
            domains,
            source: Source::Recorded,
        }
    }
}

/// A project folder as the record keys it.
pub fn key(dir: &Path) -> String {
    let abs = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| dir.to_path_buf(), |c| c.join(dir))
    };
    abs.canonicalize()
        .unwrap_or(abs)
        .to_string_lossy()
        .into_owned()
}

/// The authority as doctor and `--check` see it: looked at, never made.
#[derive(Debug)]
pub struct Authority {
    pub ca: Option<Ca>,
    /// It is there and cannot be used (unreadable, expiring): `doze trust --rotate` replaces it.
    pub broken: Option<String>,
}

impl Authority {
    pub fn probe(home: &Path) -> Authority {
        match Ca::probe(&ca_dir(home)) {
            Ok(ca) => Authority { ca, broken: None },
            Err(e) => Authority {
                ca: None,
                broken: Some(e.to_string()),
            },
        }
    }
}

/// The request that sets the stack's domains up: its routes, the authority when there is one, and the stale routes
/// removed in the same prompt.
pub fn request(home: &Path, stack: &StackDomains, ca: Option<Ca>) -> TrustRequest {
    request_with(&Routes::open(home), stack, ca)
}

/// [`request`], given the routes record: the routes it prunes are the ones doze-names calls left behind.
pub fn request_with(routes: &Routes, stack: &StackDomains, ca: Option<Ca>) -> TrustRequest {
    TrustRequest {
        domains: stack.domains.clone(),
        ca,
        prune: routes.stale(),
        home: Some(routes.home().to_path_buf()),
    }
}

/// Doctor's lines for the stack's domains. None for a stack that declares none and a machine with no stale route.
pub fn checks(m: &Machine, stack: Option<&StackDomains>) -> Vec<Check> {
    let home = m.home();
    let empty = StackDomains {
        dir: String::new(),
        domains: Vec::new(),
        source: Source::Recorded,
    };
    let stack = stack.unwrap_or(&empty);
    let auth = Authority::probe(home);
    let uses = uses_doze_ca(home, stack);
    let mut out = Vec::new();
    if !stack.domains.is_empty() {
        let says =
            |state, detail: &str| Check::new("domains: certificate authority", state, detail);
        match (&auth.broken, uses, &auth.ca) {
            (Some(why), _, _) => out.push(
                Check::step("domains: certificate authority", false, why.clone()).fix(FIX_ROTATE),
            ),
            (None, None, _) => out.push(says(
                State::NotChecked,
                "whether a domain is served from the doze authority is known once the stack is up",
            )),
            (None, Some(true), None) => out.push(says(
                State::NotChecked,
                "none made yet: the daemon makes it when a stack serves a domain over https",
            )),
            _ => {}
        }
    }
    let ca = auth.ca.filter(|_| uses == Some(true));
    let req = request(home, stack, ca);
    if req.domains.is_empty() && req.prune.is_empty() {
        return out;
    }
    let steps = trust_status(&req);
    out.extend(steps.into_iter().map(|s| {
        let detail = if s.done {
            s.detail
        } else {
            format!("{} — run {FIX_DOMAINS} (one sudo)", s.detail)
        };
        Check::step(format!("domains: {}", s.name), s.done, detail).fix(FIX_DOMAINS)
    }));
    if !stack.domains.is_empty()
        && let Some(h) = Registry::open(home, "doze doctor")
            .ingress_tls_holder()
            .filter(|e| u32::try_from(e.pid).is_ok_and(doze_os::process::alive))
    {
        out.push(Check::new(
            "domains: https",
            State::Ok,
            format!(
                "{} (pid {}) is serving https:// for the domains",
                h.owner, h.pid
            ),
        ));
    }
    out
}

/// Every stack whose domains this machine looks after: each project folder the routes record says declared a domain
/// when it last came up, then `also` (the folder doctor runs in), once each, sorted.
pub fn every(home: &Path, also: Option<&Path>) -> Vec<StackDomains> {
    let routes = Routes::open(home);
    let mut dirs: Vec<String> = routes
        .recorded()
        .iter()
        .flat_map(|d| routes.claimants(d))
        .collect();
    dirs.extend(also.map(key));
    dirs.order();
    dirs.dedup();
    dirs.iter()
        .map(|d| StackDomains::recorded(home, Path::new(d)))
        .collect()
}

/// Doctor's domain lines for every stack in `stacks`, each line once with the stacks it is about (`Check::stacks`):
/// a route is its stack's, the authority every stack's that serves from it, a stale route nobody's. With no stack
/// declaring a domain, the stale routes alone.
pub fn checks_for(m: &Machine, stacks: &[StackDomains]) -> Vec<Check> {
    let mut out: Vec<Check> = Vec::new();
    let declaring: Vec<&StackDomains> = stacks.iter().filter(|s| !s.domains.is_empty()).collect();
    for s in &declaring {
        for c in checks(m, Some(s)) {
            let about = !c
                .name
                .strip_prefix("domains: ")
                .is_some_and(|n| n.starts_with(doze_names::setup::trust::STALE_ROUTE));
            let at = match out.iter().position(|o| o.name == c.name) {
                Some(i) => i,
                None => {
                    out.push(c);
                    out.len() - 1
                }
            };
            if let Some(o) = out
                .get_mut(at)
                .filter(|o| about && !o.stacks.contains(&s.dir))
            {
                o.stacks.push(s.dir.clone());
            }
        }
    }
    if declaring.is_empty() {
        out = checks(m, None);
    }
    out
}

/// Whether the stack's domains need nothing done.
pub fn set_up(m: &Machine, stack: Option<&StackDomains>) -> bool {
    checks(m, stack).iter().all(|c| c.state != State::Fail)
}

/// Whether the stack serves a domain from the doze authority, so the authority must be trusted here (Go `usesDozeCA`:
/// a domain without the person's own certificate). Its daemon registers each domain in the zone with the certificate
/// the person brought, if any; `None` while none is registered (the stack is not up), when nothing says.
pub fn uses_doze_ca(home: &Path, stack: &StackDomains) -> Option<bool> {
    let zone = Registry::open(home, "doze doctor");
    let found: Vec<doze_names::Entry> = stack
        .domains
        .iter()
        .filter_map(|d| zone.lookup(d))
        .collect();
    if found.is_empty() {
        return None;
    }
    Some(found.iter().any(|e| e.cert.is_empty()))
}
