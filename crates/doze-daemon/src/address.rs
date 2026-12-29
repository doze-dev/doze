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
            uses: self.inner.uses.clone(),
            shares: self.inner.shares.clone(),
            kept_off: self.kept_off(),
            kept: self.inner.kept.clone(),
            names_lost: self.zone().is_some_and(|z| z.lost()),
        }
    }

    pub(crate) fn zone(&self) -> Option<std::sync::Arc<crate::names::Zone>> {
        let live = self.inner.live.as_ref()?;
        Some(live.front().zone().clone())
    }

    /// Looks whether this machine still leads names somewhere, before a snapshot is made for a person. A change is told to
    /// everybody who follows the stack.
    pub(crate) async fn look_at_names(&self) {
        let Some(zone) = self.zone().filter(|z| z.addressing().named()) else {
            return;
        };
        if let Ok(true) = doze_os::task::blocking(move || zone.look()).await {
            self.engine().nudge();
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

/// What Open opens for an instance: an https domain; a module's own URL when it is http, and so a block's own `url`;
/// an app's main listener when it speaks http (a TCP one has no web URL), through the front door when it routes the
/// name. A task opens nothing.
pub(crate) fn open_of(
    kind: doze_config::Kind,
    l: &crate::Labels,
    main: Option<&doze_module_proto::msg::instance::Granted>,
) -> Open {
    use doze_config::Kind;
    let web = |u: &str| u.starts_with("http://") || u.starts_with("https://");
    let own = kind == Kind::Module || l.own_url;
    match main.filter(|m| !m.url.is_empty()) {
        _ if kind == Kind::Task => Open::Nothing,
        _ if !l.https.is_empty() => Open::At(l.https.clone()),
        _ if own && web(&l.url) => Open::At(l.url.clone()),
        _ if own => Open::Nothing,
        Some(m) if !m.hosts.is_empty() && !l.domain.is_empty() => Open::Name,
        Some(_) => Open::Address,
        None => Open::Nothing,
    }
}

/// What Open opens for a service with a web page of its own (doze.hcl `console`), whatever its port speaks: the page, by
/// the service's name when its grant leads the name to a listener, else (names off) where the program serves it.
pub(crate) fn open_page(
    page: doze_config::console::Console,
    grant: Option<&crate::planners::Grant>,
) -> Open {
    let led = |g: &crate::planners::Grant| g.listeners.values().any(|l| l.hosts.contains(&g.host));
    if grant.is_some_and(led) {
        Open::Page(page)
    } else {
        Open::At(page.url)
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
        Open::Page(page) => names
            .and_then(|n| Some(page_at(page, &n.url_for(domain)?, n)))
            .unwrap_or_else(|| page.url.clone()),
    }
}

/// `page` at `url`, which the registry gives the name that leads to it. With no front door to speak http for a page that
/// speaks TLS, it is reached as it is.
fn page_at(page: &doze_config::console::Console, url: &str, names: &doze_names::Peek) -> String {
    let bare = page.tls && names.front_door_port().is_none();
    let rest = url.strip_prefix("http://").filter(|_| bare);
    let url = rest.map_or_else(|| url.to_owned(), |r| format!("https://{r}"));
    url + &page.path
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
    /// A container's or a service's own `url` at that address (`doze_config::url`); empty for a block without one.
    pub url: String,
    /// `url` as it is shown, when it holds a secret ([`doze_control::InstanceView::url_shown`]).
    pub url_shown: String,
    /// A container's ports beside its main one ([`doze_control::InstanceView::ports`]).
    pub ports: Vec<doze_control::PortView>,
}

/// [`Declared`] for `i` of `cfg`, the names registry as `names` read it.
#[must_use]
pub fn declared(
    cfg: &doze_config::Config,
    i: &doze_config::Instance,
    names: &doze_names::Peek,
) -> Declared {
    let on = cfg.defaults.names;
    // A shared container has no address of this stack's, but a name in it.
    let shared = i.shared().filter(|_| on);
    let shared = shared.and_then(|_| cfg.declared_container(&i.name));
    let addr = match shared {
        Some(c) => c.address.clone(),
        None => doze_config::instance_addr(i, &doze_config::NoModules).unwrap_or_default(),
    };
    let by_name = on && fronted_by_name(i);
    let domain = if shared.is_some() {
        doze_config::split_host_port(&addr).map_or_else(String::new, |(host, _)| host)
    } else if on && (by_name || (!addr.is_empty() && !addr.starts_with("unix:"))) {
        cfg.domain_for(&i.name)
    } else {
        String::new()
    };
    let address = doze_control::address::address(&domain, &addr);
    let url = if i.enabled {
        doze_config::url::at(&i.url, &address)
    } else {
        String::new()
    };
    let page = doze_config::console::of(i).filter(|_| i.enabled);
    let ports = ports_declared(cfg, i, &domain);
    let beside = crate::ports_beside::declared_page(i, &ports, !domain.is_empty());
    let open = if i.kind() == doze_config::Kind::Task {
        Open::Nothing
    } else if let Some(page) = page {
        let led = by_name || (on && !i.no_routes && crate::entry::page_beside(i).is_some());
        if led {
            Open::Page(page)
        } else {
            Open::At(page.url)
        }
    } else if let Some(open) = beside {
        open
    } else if let Some(first) = i.domains.first().filter(|_| on) {
        Open::At(format!(
            "https://{}",
            doze_names::domains::route_domain(first)
        ))
    } else if doze_config::url::is_web(&url) {
        Open::At(url.clone())
    } else if !url.is_empty() {
        Open::Nothing
    } else if by_name {
        Open::Name
    } else if crate::entry::serves_http(i) && i.enabled {
        Open::Address
    } else {
        Open::Nothing
    };
    let open_url = match (&open, doze_control::address::port_of(&address)) {
        (Open::Name, Some(port)) => names.url_at(&domain, port),
        (Open::Page(p), _) => page_at(p, &names.url_at(&domain, &p.port.to_string()), names),
        _ => open_url(&open, &domain, &address, None),
    };
    let url_shown = match i.url_shown(&address) {
        Some(shown) if !url.is_empty() => shown,
        _ => String::new(),
    };
    Declared {
        ports,
        endpoint: if by_name { domain.clone() } else { addr },
        domain,
        address,
        open_url,
        url,
        url_shown,
    }
}

/// Where the `port` blocks of `i` will be reached: at its `domain`, or on 127.0.0.1. Those of a shared container with
/// names off are not known until its daemon says them.
fn ports_declared(
    cfg: &doze_config::Config,
    i: &doze_config::Instance,
    domain: &str,
) -> Vec<doze_control::PortView> {
    let shared = i.shared().and_then(|_| cfg.declared_container(&i.name));
    let at = |p: &doze_config::model::ContainerPort| match shared {
        Some(_) if domain.is_empty() => String::new(),
        Some(c) => c.port_addresses.get(&p.name).cloned().unwrap_or_default(),
        None if domain.is_empty() => format!("{}:{}", doze_bind::LOOPBACK, p.port),
        None => format!("{domain}:{}", p.port),
    };
    let each = i.ports.iter();
    each.map(|p| crate::ports_beside::view(i, p, at(p)))
        .collect()
}

/// The `url` a view says for an instance whose own URL the labels hold as `url`: an app's is what Open opens (the
/// registry's, so never port-less while something other than doze holds :80), and a TCP app has none (it is no web
/// thing; the plan's `http://name:port` for it was a guess). One that is the instance's `own` to say is said as it
/// is: a module's connection URL, the `url` a container's or a service's block writes.
pub(crate) fn url(own: bool, open: &Open, url: String, open_url: &str) -> String {
    match open {
        _ if own => url,
        Open::Name | Open::Address | Open::Page(_) => open_url.to_owned(),
        Open::Nothing => String::new(),
        Open::At(_) => url,
    }
}

/// Whether the front door serves `i` over http by its name once its stack is up (names on): the rule `fronted_one`
/// fronts an app by (a command with a port that is not `direct`, a container with a port that is not a known database
/// image, never a UDP port), and only while it is enabled and keeps its routes.
#[must_use]
pub fn fronted_by_name(i: &doze_config::Instance) -> bool {
    let page = crate::ports_beside::page(i);
    page == Some(doze_config::container_ports::Page::Main) && i.enabled && !i.no_routes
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

    /// A URL that is the instance's own to say is said as it is, whatever Open opens; any other is what Open opens.
    #[test]
    fn an_own_url_is_said_as_written_and_any_other_is_what_open_opens() {
        let pg = "postgres://shop:shop@db.shop.doze:5432/shop".to_owned();
        assert_eq!(super::url(true, &Open::Nothing, pg.clone(), ""), pg);
        assert_eq!(super::url(false, &Open::Nothing, pg.clone(), ""), "");
        let open = "http://api.shop.doze";
        assert_eq!(super::url(false, &Open::Name, pg.clone(), open), open);
        assert_eq!(super::url(false, &Open::Address, pg.clone(), open), open);
        assert_eq!(
            super::url(false, &Open::At(pg.clone()), pg.clone(), open),
            pg
        );
    }

    /// A block's own `url` opens only when it is a web one, as a module's does; a database's opens nothing.
    #[test]
    fn open_follows_an_own_url_as_it_follows_a_modules() {
        use doze_config::Kind;
        let main = doze_module_proto::msg::instance::Granted {
            addr: "db.shop.doze:5432".into(),
            url: "http://db.shop.doze:5432".into(),
            hosts: vec!["db.shop.doze".into()],
            backend: doze_module_proto::msg::instance::Address::Tcp("127.0.0.1:41999".into()),
        };
        let labels = |url: &str, own_url: bool| crate::Labels {
            url: url.into(),
            own_url,
            domain: "db.shop.doze".into(),
            ..crate::Labels::default()
        };
        for kind in [Kind::Container, Kind::Service] {
            let l = labels("postgres://db.shop.doze:5432", true);
            assert_eq!(super::open_of(kind, &l, Some(&main)), Open::Nothing);
            let l = labels("http://db.shop.doze:5432/ui", true);
            assert_eq!(
                super::open_of(kind, &l, Some(&main)),
                Open::At("http://db.shop.doze:5432/ui".into())
            );
            // Without one: as before, the front door's name.
            let l = labels("http://db.shop.doze:5432", false);
            assert_eq!(super::open_of(kind, &l, Some(&main)), Open::Name);
        }
    }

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
container "db" {
  image = "ghcr.io/acme/store:1"
  port  = 5433
  url   = "postgres://shop:shop@$HOST:$PORT/shop"
}
container "admin" {
  image = "ghcr.io/acme/admin:1"
  port  = 8082
  url   = "http://$HOST:$PORT/ui"
}
service "cache" {
  run  = "./cache --port $PORT"
  port = 6379
  url  = "redis://$HOST:$PORT/0"
}
container "gone" {
  image   = "ghcr.io/acme/store:1"
  port    = 5434
  url     = "postgres://$HOST:$PORT"
  enabled = false
}
container "store" {
  image       = "postgres:18"
  port        = 5432
  shared      = true
  shared_name = "analytics"
  url         = "postgres://$HOST:$PORT"
}
"#;

    /// [`STOPPED`], loaded in a folder named for the test that asks.
    fn stopped(test: &str) -> doze_config::Config {
        loaded(test, STOPPED)
    }

    fn loaded(test: &str, hcl: &str) -> doze_config::Config {
        let dir = std::env::temp_dir().join(format!("doze-daemon-{test}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("doze.hcl").to_string_lossy().into_owned();
        let home = dir.join("home").to_string_lossy().into_owned();
        let env = std::collections::BTreeMap::from([
            ("DOZE_HOME".to_owned(), home),
            // The machine leads names here.
            ("DOZE_ZONE".to_owned(), "on".to_owned()),
        ]);
        let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
            doze_config::parse(hcl, &path, o, false)
        })
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        cfg
    }

    /// Every kind of block a stopped stack has, with the front door held and not: the address and the URL it will
    /// have, made by the running daemon's rules.
    #[test]
    fn a_stopped_stack_is_addressed_as_it_will_be_once_up() {
        let cfg = stopped("stopped");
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
            // A block that writes a `url` has said what its port speaks: nothing a browser opens unless it is http,
            // and then the URL as written, not the front door's.
            ("db", "db.shop.doze:5433", "", ""),
            (
                "admin",
                "admin.shop.doze:8082",
                "http://admin.shop.doze:8082/ui",
                "http://admin.shop.doze:8082/ui",
            ),
            ("cache", "cache.shop.doze:6379", "", ""),
            ("gone", "gone.shop.doze:5434", "", ""),
            // Shared: by the name this stack has for it, at the port every stack has.
            ("store", "store.shop.doze:5432", "", ""),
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

    /// The `url` each block writes, at the address it will have; none for a block that writes none.
    #[test]
    fn a_stopped_stack_says_the_urls_its_blocks_write() {
        let (cfg, held) = (stopped("urls"), peek(FRONTED));
        let urls = [
            ("db", "postgres://shop:shop@db.shop.doze:5433/shop"),
            ("admin", "http://admin.shop.doze:8082/ui"),
            ("cache", "redis://cache.shop.doze:6379/0"),
            // Out of the run: no URL, as a running daemon says none for it.
            ("gone", ""),
            ("store", "postgres://store.shop.doze:5432"),
            // No `url` written: none said here, as before the argument existed.
            ("pg", ""),
            ("site", ""),
            ("api", ""),
        ];
        for (name, url) in urls {
            let d = super::declared(&cfg, cfg.instance(name).unwrap(), &held);
            assert_eq!(d.url, url, "{name}");
        }
        // What the url says decides how the port is fronted: a TCP listener for a database, whatever its image.
        assert!(!crate::entry::serves_http(cfg.instance("db").unwrap()));
        assert!(!crate::entry::serves_http(cfg.instance("cache").unwrap()));
        assert!(crate::entry::serves_http(cfg.instance("admin").unwrap()));
        assert!(crate::entry::serves_http(cfg.instance("site").unwrap()));
    }

    const PAGES: &str = r#"
stack = "shop"
defaults {
  names = true
}
service "mail" {
  run     = "./mail --smtp $PORT"
  port    = 2525
  console = "http://127.0.0.1:8025/inbox"
}
service "queue" {
  run     = "./queue --port $PORT"
  port    = 5672
  url     = "amqp://$HOST:$PORT"
  console = "https://127.0.0.1:15672"
}
service "same" {
  run     = "./same --port $PORT"
  port    = 9001
  console = "http://localhost:9001/ui"
}
service "away" {
  run     = "./away --port $PORT"
  port    = 2526
  console = "http://mail.example.com:8025"
}
service "worker" {
  run     = "./worker"
  console = "http://127.0.0.1:7000"
}
app "site" {
  run     = "./site"
  port    = 3000
  console = "http://127.0.0.1:9229"
}
"#;

    /// A service's `console` on this machine is what its name opens, whatever its port speaks, with the front door
    /// doze's and not.
    #[test]
    fn a_stopped_services_console_is_what_its_name_will_open() {
        let cfg = loaded("pages", PAGES);
        let (held, free) = (peek(FRONTED), peek("{}"));
        let own = "http://127.0.0.1:7000";
        let rows = [
            (
                "mail",
                "http://mail.shop.doze/inbox",
                "http://mail.shop.doze:8025/inbox",
            ),
            // It speaks TLS, which the front door does for who asks for it by http.
            (
                "queue",
                "http://queue.shop.doze",
                "https://queue.shop.doze:15672",
            ),
            // At the service's own port, which the name leads to as it is.
            (
                "same",
                "http://same.shop.doze/ui",
                "http://same.shop.doze:9001/ui",
            ),
            // On another host it is not doze's to lead to, and an app's name is the app: as without a console.
            (
                "away",
                "http://away.shop.doze",
                "http://away.shop.doze:2526",
            ),
            (
                "site",
                "http://site.shop.doze",
                "http://site.shop.doze:3000",
            ),
            // Without a port there is no name: the page is where the program serves it.
            ("worker", own, own),
        ];
        for (name, open_held, open_free) in rows {
            let i = cfg.instance(name).unwrap();
            assert_eq!(
                super::declared(&cfg, i, &held).open_url,
                open_held,
                "{name}"
            );
            assert_eq!(
                super::declared(&cfg, i, &free).open_url,
                open_free,
                "{name}"
            );
        }
    }
}
