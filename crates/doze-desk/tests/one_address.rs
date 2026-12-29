//! One address, one owner, on the app's surfaces. The daemon makes each instance's `address` and `open_url`
//! (doze-cli's `tests/one_address.rs` holds the daemon, `doze status` and its `--json` to that through up, a crash,
//! off, a taken front door and down); here every surface the app draws from a view shows exactly those, for each
//! state and kind: the instance page (its Open and its Address row), the stack page's row, the Library's pill and the
//! menu bar's Open. A stopped stack's rows show what `doze --json status` made by the same rules.
#![allow(clippy::disallowed_methods, reason = "a test draws for nobody")]
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::expect_used,
    clippy::indexing_slicing
)] // test code

use doze_control::InstanceView;
use doze_desk::library::{Hints, library};
use doze_desk::overview::{Shape, home, stopped_home};
use doze_desk::page::instance::instance_page;
use doze_desk::page::time::Zone;
use doze_desk::{Conn, StackKey, StackView};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

fn stack(instances: Vec<InstanceView>, running: bool) -> StackView {
    let mut st = StackView::new(StackKey::new("one-address"));
    st.name = "shop".into();
    st.running = running;
    st.link.conn = Conn::Live;
    st.idle_timeout = Duration::from_secs(120);
    st.instances = Arc::new(instances);
    st
}

/// An instance as the daemon sends it, in `state`, with the address and URL it made.
fn view(name: &str, kind: &str, state: &str, address: &str, open: &str) -> InstanceView {
    InstanceView {
        name: name.into(),
        kind: kind.into(),
        state: state.into(),
        domain: format!("{name}.shop.doze"),
        endpoint: format!(
            "127.0.0.4:{}",
            address.rsplit_once(':').map_or("", |(_, p)| p)
        ),
        address: address.into(),
        open_url: open.into(),
        url: if kind == "module" {
            String::new()
        } else {
            open.into()
        },
        disabled: state == "disabled",
        pid: i64::from(state == "active"),
        declared: true,
        ..InstanceView::default()
    }
}

/// Every surface's word for `v`'s address and what Open opens.
fn surfaces(v: &InstanceView) {
    let now = SystemTime::now();
    let st = stack(vec![v.clone()], true);
    let open = (!v.open_url.is_empty()).then_some(v.open_url.as_str());
    let page = instance_page(&st, &v.name, None, now, Zone::UTC);
    assert_eq!(page.url(), open, "the instance page's Open, {v:?}");
    let row = page.connect.iter().find(|r| r.k == "Address");
    assert_eq!(
        row.map(|r| r.v.as_str()),
        (!v.address.is_empty()).then_some(v.address.as_str()),
        "the instance page's Address, {v:?}"
    );
    let h = home(&st, now);
    let r = &h
        .groups
        .iter()
        .flat_map(|g| &g.rows)
        .find(|r| r.name == v.name)
        .unwrap();
    let shown = open.unwrap_or(&v.address);
    assert_eq!(r.address, shown, "the stack page's row, {v:?}");
    assert_eq!(r.url, open.unwrap_or(""), "the stack page's Open, {v:?}");
    let lib = library(std::slice::from_ref(&st), &|_| None, Hints::default(), now);
    let pill = &lib.stacks[0].addresses[0];
    assert_eq!(
        (pill.text.as_str(), pill.url.as_str()),
        (open.unwrap_or(&v.domain), open.unwrap_or("")),
        "the Library's pill, {v:?}"
    );
    // `doze status`'s table and --json print `address` through this one function.
    assert_eq!(doze_control::address::of(v), v.address);
}

/// A container's other ports are among its connect rows, each by its name; one that a browser opens as its URL.
#[test]
fn a_containers_other_ports_are_beside_its_address() {
    let mut v = view(
        "queue",
        "container",
        "active",
        "queue.shop.doze:5672",
        "http://queue.shop.doze",
    );
    let port = |name: &str, address: &str, url: &str| doze_control::PortView {
        name: name.into(),
        address: address.into(),
        url: url.into(),
        ..Default::default()
    };
    let web = port(
        "web",
        "queue.shop.doze:15672",
        "http://queue.shop.doze:15672",
    );
    v.ports = vec![
        // Its card is where the page says that nothing listens there.
        doze_control::PortView {
            unopened: 15672,
            ..web
        },
        port("dns", "queue.shop.doze:53", ""),
    ];
    surfaces(&v);
    let st = stack(vec![v], true);
    let page = instance_page(&st, "queue", None, SystemTime::now(), Zone::UTC);
    let rows = page.connect.iter().filter(|r| r.k.starts_with("Port "));
    let (rows, notes): (Vec<_>, Vec<_>) = rows
        .map(|r| ((r.k.as_str(), r.v.as_str(), r.copy.as_str()), &r.note))
        .unzip();
    assert!(
        notes[0].contains("nothing listens on its port 15672"),
        "{notes:?}"
    );
    assert!(notes[1].is_empty() && page.unwell.is_empty(), "no failure");
    let (web, dns) = ("http://queue.shop.doze:15672", "queue.shop.doze:53");
    assert_eq!(rows, [("Port web", web, web), ("Port dns", dns, dns)]);
}

#[test]
fn every_surface_shows_what_the_daemon_said() {
    let cases = [
        // up, the front door doze's
        view(
            "api",
            "app",
            "active",
            "api.shop.doze:8080",
            "http://api.shop.doze",
        ),
        // up, something else on :80: the registry's port-ful URL
        view(
            "api",
            "app",
            "active",
            "api.shop.doze:8080",
            "http://api.shop.doze:8080",
        ),
        // asleep, crashing, failed, off: the address does not move with the state
        view(
            "api",
            "app",
            "reaped",
            "api.shop.doze:8080",
            "http://api.shop.doze",
        ),
        view(
            "api",
            "app",
            "crashing",
            "api.shop.doze:8080",
            "http://api.shop.doze",
        ),
        view(
            "api",
            "app",
            "failed",
            "api.shop.doze:8080",
            "http://api.shop.doze",
        ),
        view(
            "api",
            "app",
            "disabled",
            "api.shop.doze:8080",
            "http://api.shop.doze",
        ),
        // a database container: TCP at its name and port, nothing to open
        view("pg", "container", "active", "pg.shop.doze:5432", ""),
        // an app with its own domain
        view(
            "web",
            "app",
            "active",
            "web.shop.doze:3000",
            "https://dev.acme.com",
        ),
    ];
    for v in &cases {
        surfaces(v);
    }
}

/// A container and a service that write a `url` in doze.hcl: the row, the page's Connect rows, the menu of copies and
/// the menu bar say it as they say a module's connection string, password and all, and nothing offers to open it.
#[test]
fn a_blocks_own_url_reads_as_a_modules_connection_string() {
    let (url, now) = (
        "postgres://shop:pw@db.shop.doze:5432/shop",
        SystemTime::now(),
    );
    let mut seen = Vec::new();
    for kind in ["container", "service", "module"] {
        let mut v = view("db", kind, "active", "db.shop.doze:5432", "");
        (v.url, v.env_var) = (url.into(), "DB_URL".into());
        let st = stack(vec![v], true);
        let page = instance_page(&st, "db", None, now, Zone::UTC);
        assert_eq!(page.url(), None, "{kind}");
        let rows: Vec<(String, String, String)> = page
            .connect
            .iter()
            .map(|r| (r.k.clone(), r.v.clone(), r.copy.clone()))
            .collect();
        let row = |k: &str, v: &str, copy: &str| (k.into(), v.into(), copy.into());
        assert!(rows.contains(&row("URL", url, url)), "{kind}: {rows:?}");
        assert!(
            rows.contains(&row("Env var", "DB_URL", &format!("export DB_URL={url}"))),
            "{kind}: {rows:?}"
        );
        let h = home(&st, now);
        let r = h.groups.iter().flat_map(|g| &g.rows).next().unwrap();
        assert_eq!((r.address.as_str(), r.url.as_str()), (url, ""), "{kind}");
        let pane = doze_desk::overview::pane(&st, "db", now).unwrap();
        assert_eq!(pane.connect, page.connect, "{kind}: the pane and the page");
        seen.push(rows);
    }
    assert!(seen.windows(2).all(|w| w[0] == w[1]), "{seen:?}");
}

/// An IPv6 endpoint: the daemon's address keeps its brackets out, and no surface cuts it at the first colon.
#[test]
fn an_ipv6_address_is_not_cut() {
    let mut v = view("db", "service", "active", "db.shop.doze:5432", "");
    v.endpoint = "[::1]:5432".into();
    assert_eq!(
        doze_control::address::address(&v.domain, &v.endpoint),
        v.address
    );
    surfaces(&v);
    // A view from before the field: the same rule on the endpoint.
    v.address.clear();
    let w = doze_control::words::instance(&v);
    assert_eq!(
        doze_display::address(&w).as_deref(),
        Some("db.shop.doze:5432")
    );
}

/// A stopped stack's row shows what `doze --json status` made, never a guess from the file.
#[test]
fn a_stopped_stack_shows_what_doze_status_made() {
    let json = r#"{"data":{"services":[
        {"name":"api","group":"app","enabled":true,"endpoint":"api.shop.doze","domain":"api.shop.doze","address":"api.shop.doze:8080","openUrl":"http://api.shop.doze"},
        {"name":"pg","group":"container","enabled":true,"endpoint":"127.0.0.1:5432","domain":"pg.shop.doze","address":"pg.shop.doze:5432"}]}}"#;
    let shape = Shape::read(Some(json));
    let h = stopped_home(&stack(Vec::new(), false), &shape, SystemTime::now());
    let rows: Vec<(&str, &str)> = h
        .groups
        .iter()
        .flat_map(|g| &g.rows)
        .map(|r| (r.name.as_str(), r.address.as_str()))
        .collect();
    assert!(rows.contains(&("api", "http://api.shop.doze")), "{rows:?}");
    assert!(rows.contains(&("pg", "pg.shop.doze:5432")), "{rows:?}");
}
