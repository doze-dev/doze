//! An instance's finished address and the URL Open opens, made as its view is: the daemon is the one owner of where
//! a running stack is reached ([`InstanceView::address`], [`InstanceView::open_url`]), and every surface prints them.
//! `doze status` with no daemon makes a stopped stack's with the same rule ([`declared`]).
//!
//! [`InstanceView::address`]: doze_control::InstanceView::address
//! [`InstanceView::open_url`]: doze_control::InstanceView::open_url

use crate::view::Open;

impl crate::Daemon {
    /// The names registry read once (names on, and a front): the URLs a snapshot of views is made with.
    pub(crate) fn names(&self) -> Option<doze_names::Peek> {
        self.inner.live.as_ref().and_then(crate::live::Live::names)
    }

    /// What a snapshot of views reads besides the engine and the config, read once for it.
    pub(crate) fn around(&self) -> crate::view::Around {
        crate::view::Around {
            names: self.names(),
            held: self.inner.held.clone(),
        }
    }

    /// Each change to the names registry: a view's URL may have moved with it (the front door taken or let go).
    pub(crate) fn names_changes(&self) -> Option<tokio::sync::watch::Receiver<u64>> {
        self.inner
            .live
            .as_ref()
            .and_then(crate::live::Live::names_changes)
    }
}

/// What Open opens for an instance: an https domain; a module's own URL when it is http; an app's main listener when it
/// speaks http (a TCP one has no web URL), through the front door when it routes the name. A task opens nothing.
pub(crate) fn open_of(
    kind: doze_config::Kind,
    l: &crate::Labels,
    main: Option<&doze_module_proto::msg::instance::Granted>,
) -> Open {
    use doze_config::Kind;
    let web = |u: &str| u.starts_with("http://") || u.starts_with("https://");
    match main.filter(|m| !m.url.is_empty()) {
        _ if kind == Kind::Task => Open::Nothing,
        _ if !l.https.is_empty() => Open::At(l.https.clone()),
        _ if kind == Kind::Module && web(&l.url) => Open::At(l.url.clone()),
        _ if kind == Kind::Module => Open::Nothing,
        Some(m) if !m.hosts.is_empty() && !l.domain.is_empty() => Open::Name,
        Some(_) => Open::Address,
        None => Open::Nothing,
    }
}

/// What Open opens for an instance with these labels at `address`, with the names registry as `names` read it
/// (`None`: names off, or not asked).
pub(crate) fn open_url(
    open: &Open,
    domain: &str,
    address: &str,
    names: Option<&doze_names::Peek>,
) -> String {
    let at_address = || {
        if address.is_empty() || address.starts_with("unix:") {
            String::new()
        } else {
            format!("http://{address}")
        }
    };
    match open {
        Open::Nothing => String::new(),
        Open::At(url) => url.clone(),
        Open::Address => at_address(),
        Open::Name => names
            .and_then(|n| n.url_for(domain))
            .unwrap_or_else(at_address),
    }
}

/// A stopped stack's instance as `doze status` says it with no daemon: where it will be reached, made by the rules a
/// running daemon uses (Go `statusData`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Declared {
    /// Where a client will connect as the config says it: the name alone for an app the front door serves by name.
    pub endpoint: String,
    /// Its name in the zone, names on; never for a socket.
    pub domain: String,
    /// [`doze_control::address::address`] of the two.
    pub address: String,
    /// What Open will open once it is up (`open_url`'s rule, with the registry as it is now).
    pub open_url: String,
}

/// [`Declared`] for `i` of `cfg`, the names registry as `names` read it.
#[must_use]
pub fn declared(
    cfg: &doze_config::Config,
    i: &doze_config::Instance,
    names: &doze_names::Peek,
) -> Declared {
    let on = cfg.defaults.names;
    let addr = doze_config::instance_addr(i, &doze_config::NoModules).unwrap_or_default();
    let by_name = on && fronted_by_name(i);
    let domain = if on && (by_name || (!addr.is_empty() && !addr.starts_with("unix:"))) {
        cfg.domain_for(&i.name)
    } else {
        String::new()
    };
    let address = doze_control::address::address(&domain, &addr);
    let open = if i.kind() == doze_config::Kind::Task {
        Open::Nothing
    } else if let Some(first) = i.domains.first().filter(|_| on) {
        Open::At(format!(
            "https://{}",
            doze_names::domains::route_domain(first)
        ))
    } else if by_name {
        Open::Name
    } else if crate::entry::serves_http(i) && i.enabled {
        Open::Address
    } else {
        Open::Nothing
    };
    let open_url = match (&open, doze_control::address::port_of(&address)) {
        (Open::Name, Some(port)) => names.url_at(&domain, port),
        _ => open_url(&open, &domain, &address, None),
    };
    Declared {
        endpoint: if by_name { domain.clone() } else { addr },
        domain,
        address,
        open_url,
    }
}

/// The `url` a view says for an instance whose own URL the labels hold as `url`: an app's is what Open opens (the
/// registry's, so never port-less while something other than doze holds :80), and a TCP app has none (it is no web
/// thing; the plan's `http://name:port` for it was a guess). A module's is its module's connection URL.
pub(crate) fn url(kind: &str, open: &Open, url: String, open_url: &str) -> String {
    match open {
        _ if kind == "module" => url,
        Open::Name | Open::Address => open_url.to_owned(),
        Open::Nothing => String::new(),
        Open::At(_) => url,
    }
}

/// Whether the front door serves `i` over http by its name once its stack is up (names on): the rule `fronted_one`
/// fronts an app by (a command with a port that is not `direct`, a container with a port that is not a known database
/// image, never a UDP port), and only while it is enabled and keeps its routes.
#[must_use]
pub fn fronted_by_name(i: &doze_config::Instance) -> bool {
    crate::entry::serves_http(i) && i.enabled && !i.no_routes
}

#[cfg(test)]
mod tests {
    use super::{Open, open_url};

    fn peek(json: &str) -> doze_names::Peek {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("doze-daemon-address-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("names.json"),
            json.replace("PID", &std::process::id().to_string()),
        )
        .unwrap();
        let p = doze_names::peek(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        p
    }

    const ROUTED: &str = r#"{"api.shop.doze":{"pid":PID,"target":"127.0.0.4:8080"}}"#;
    const FRONTED: &str = r#"{"api.shop.doze":{"pid":PID,"target":"127.0.0.4:8080"},"_ingress":{"pid":PID,"target":"0.0.0.0:80"}}"#;

    /// Every kind of Open, with the front door held by doze, by something else (no holder), and names off.
    #[test]
    fn open_follows_the_registry_for_a_fronted_name_only() {
        let (d, a) = ("api.shop.doze", "api.shop.doze:8080");
        let fronted = peek(FRONTED);
        let routed = peek(ROUTED);
        let cases: [(Open, Option<&doze_names::Peek>, &str); 8] = [
            (Open::Name, Some(&fronted), "http://api.shop.doze"),
            (Open::Name, Some(&routed), "http://api.shop.doze:8080"),
            (Open::Name, None, "http://api.shop.doze:8080"),
            (Open::Address, Some(&fronted), "http://api.shop.doze:8080"),
            (
                Open::At("https://dev.acme.com".into()),
                Some(&fronted),
                "https://dev.acme.com",
            ),
            (
                Open::At("http://local.shop.doze:4566".into()),
                None,
                "http://local.shop.doze:4566",
            ),
            (Open::Nothing, Some(&fronted), ""),
            (Open::Address, None, "http://api.shop.doze:8080"),
        ];
        for (open, names, want) in cases {
            assert_eq!(open_url(&open, d, a, names), want, "{open:?}");
        }
        assert_eq!(open_url(&Open::Address, d, "unix:/a.sock", None), "");
        assert_eq!(open_url(&Open::Name, d, "", None), "");
    }

    const STOPPED: &str = r#"
stack = "shop"
defaults {
  names = true
}
app "api" {
  run  = "go run ."
  port = 8080
}
app "web" {
  run     = "bun dev"
  port    = 3000
  domains = ["*.dev.acme.com"]
}
app "raw" {
  run    = "./raw"
  port   = 9000
  direct = true
}
app "off" {
  run     = "./off"
  port    = 9200
  enabled = false
}
app "dns" {
  run      = "./dns"
  port     = 5353
  protocol = "udp"
}
container "pg" {
  image = "postgres:17"
  port  = 5432
}
container "site" {
  image = "nginx:1"
  port  = 8081
}
task "seed" {
  run = "./seed"
}
"#;

    /// Every kind of block a stopped stack has, with the front door held and not: the address and the URL it will
    /// have, made by the running daemon's rules.
    #[test]
    fn a_stopped_stack_is_addressed_as_it_will_be_once_up() {
        let dir = std::env::temp_dir().join(format!("doze-daemon-stopped-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("doze.hcl").to_string_lossy().into_owned();
        let env = std::collections::BTreeMap::from([(
            "DOZE_HOME".to_owned(),
            dir.join("home").to_string_lossy().into_owned(),
        )]);
        let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
            doze_config::parse(STOPPED, &path, o, false)
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let (held, free) = (peek(FRONTED), peek("{}"));
        // name, address, open with doze on :80, open with :80 not doze's
        let rows = [
            (
                "api",
                "api.shop.doze:8080",
                "http://api.shop.doze",
                "http://api.shop.doze:8080",
            ),
            (
                "web",
                "web.shop.doze:3000",
                "https://dev.acme.com",
                "https://dev.acme.com",
            ),
            ("raw", "raw.shop.doze:9000", "", ""),
            ("off", "off.shop.doze:9200", "", ""),
            ("dns", "dns.shop.doze:5353", "", ""),
            ("pg", "pg.shop.doze:5432", "", ""),
            (
                "site",
                "site.shop.doze:8081",
                "http://site.shop.doze",
                "http://site.shop.doze:8081",
            ),
            ("seed", "", "", ""),
        ];
        for (name, address, open_held, open_free) in rows {
            let i = cfg.instance(name).unwrap();
            let d = super::declared(&cfg, i, &held);
            assert_eq!(d.address, address, "{name}");
            assert_eq!(d.open_url, open_held, "{name}, front door doze's");
            assert_eq!(
                super::declared(&cfg, i, &free).open_url,
                open_free,
                "{name}, front door not doze's"
            );
            // Asked again, the same.
            assert_eq!(super::declared(&cfg, i, &held), d, "{name}");
        }
    }
}
