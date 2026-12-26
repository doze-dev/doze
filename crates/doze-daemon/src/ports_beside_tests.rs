#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use super::*;
use crate::view::declared;
use doze_control::InstanceView;
use std::path::Path;

const QUEUE: &str = "  image = \"rabbitmq:4-management\"\n  port = 5672\n  url = \"amqp://$HOST:$PORT\"\n  port \"web\" { port = 15672 }\n";

/// The one container of a stack `shop` with `body`, and its view as the zone grants it.
fn seen(names: bool, body: &str) -> (Instance, InstanceView, Grant) {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dzd-beside-{}-{n}", std::process::id()));
    let env = BTreeMap::from([(
        "DOZE_HOME".to_owned(),
        dir.join("home").to_string_lossy().into_owned(),
    )]);
    let path = dir.join("doze.hcl").to_string_lossy().into_owned();
    let cat = crate::entry::catalog(Path::new(&path)).unwrap();
    let src = format!(
        "stack = \"shop\"\nvariable \"pw\" {{\n  default = \"s3cret\"\n  sensitive = true\n}}\ndefaults {{\n  names = {names}\n}}\ncontainer \"queue\" {{\n{body}}}\n"
    );
    let cfg = crate::entry::with_options("0.0.0", &doze_config::NoModules, env, |o| {
        doze_config::parse(&src, &path, o, true)
    })
    .unwrap();
    let i = cfg.instance("queue").unwrap().clone();
    let f = crate::entry::fronted_one(&i, &cat, false, Path::new("/run")).unwrap();
    let how = match names {
        true => doze_bind::Addressing::Own,
        false => doze_bind::Addressing::Off,
    };
    let zone = crate::names::Zone::given(&dir.join("home"), "shop", how);
    let plan = zone.plan(std::slice::from_ref(&f)).unwrap();
    let grant = zone.grant(&plan, &f, Path::new("/run"));
    let mut l = crate::entry::label(&i, &cat, Some(&grant));
    l.endpoint = grant.listeners[MAIN].addr.clone();
    let v = declared("queue", Some(&l), None);
    (i, v, grant)
}

/// The plain name leads to the management page, and every port keeps its address.
#[tokio::test]
async fn a_page_beside_the_main_port_has_the_plain_name_and_is_what_open_opens() {
    let (_, v, grant) = seen(true, QUEUE);
    assert_eq!(grant.listeners["web"].hosts, ["queue.shop.doze"]);
    assert!(grant.listeners[MAIN].hosts.is_empty());
    assert_eq!(v.address, "queue.shop.doze:5672");
    assert_eq!(v.url, "amqp://queue.shop.doze:5672");
    assert_eq!(v.ports.len(), 1);
    let web = &v.ports[0];
    assert_eq!(
        (web.name.as_str(), web.address.as_str()),
        ("web", "queue.shop.doze:15672")
    );
    assert_eq!(web.url, "http://queue.shop.doze:15672");
    assert_eq!(
        v.open_url, web.url,
        "with no front door it is opened at its port"
    );
}

#[tokio::test]
async fn without_names_each_port_is_on_loopback_at_its_number() {
    let (_, v, _) = seen(false, QUEUE);
    assert_eq!(v.address, "127.0.0.1:5672");
    assert_eq!(v.ports[0].url, "http://127.0.0.1:15672");
    assert_eq!(v.open_url, "http://127.0.0.1:15672");
}

/// A main port that speaks http and is not the page still says where it is; one that only might have been guessed to
/// says nothing it is not.
#[tokio::test]
async fn the_main_ports_own_url_is_not_the_pages() {
    let site = "  image = \"acme/site:1\"\n  port = 8080\n  port \"web\" { port = 9000 }\n";
    let (_, v, _) = seen(false, site);
    assert_eq!(v.url, "http://127.0.0.1:8080");
    assert_eq!(v.open_url, "http://127.0.0.1:9000");
    let db = "  image = \"postgres:18\"\n  port = 5432\n  port \"metrics\" { port = 9187 }\n";
    let (_, v, _) = seen(false, db);
    assert_eq!(
        (v.url.as_str(), v.open_url.as_str()),
        ("", "http://127.0.0.1:9187")
    );
}

/// Without a page among them Open opens what it did.
#[tokio::test]
async fn a_port_that_is_no_page_changes_nothing_of_the_main_one() {
    let body = "  image = \"acme/site:1\"\n  port = 8080\n  port \"grpc\" {\n    port = 9000\n    url = \"grpc://$HOST:$PORT\"\n  }\n";
    let (_, v, grant) = seen(true, body);
    assert_eq!(grant.listeners[MAIN].hosts, ["queue.shop.doze"]);
    assert_eq!(v.ports[0].url, "grpc://queue.shop.doze:9000");
    assert_eq!(v.open_url, "http://queue.shop.doze:8080");
}

/// A `host_port` is on 127.0.0.1 beside the name, as the main port's is, and no other is.
#[tokio::test]
async fn a_host_port_is_fixed_on_loopback_beside_the_name() {
    let body = "  image = \"acme/q:1\"\n  port = 5672\n  port \"web\" {\n    port = 15672\n    host_port = 8081\n  }\n  port \"stats\" { port = 9000 }\n";
    let (i, v, _) = seen(true, body);
    assert_eq!(fixed(&i), BTreeMap::from([("web".to_owned(), 8081)]));
    assert_eq!(v.ports[0].address, "queue.shop.doze:8081");
}

/// A password in a port's `url` is hidden where the main one's is, and in what Open opens.
#[tokio::test]
async fn a_secret_in_a_ports_url_is_never_shown() {
    let body = "  image = \"acme/q:1\"\n  port = 5672\n  port \"web\" {\n    port = 15672\n    url = \"http://admin:${var.pw}@$HOST:$PORT\"\n  }\n";
    let (_, v, _) = seen(true, body);
    assert!(v.ports[0].url.contains("s3cret"));
    let shown = v.to_show();
    let all = serde_json::to_string(&shown).unwrap();
    assert!(!all.contains("s3cret"), "{all}");
    assert!(
        shown.open_url.starts_with("http://admin:"),
        "{}",
        shown.open_url
    );
}
