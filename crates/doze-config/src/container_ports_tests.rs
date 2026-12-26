use super::*;

fn at(name: &str, inside: u16) -> ContainerPort {
    ContainerPort {
        name: name.into(),
        port: inside,
        inside,
        ..ContainerPort::default()
    }
}

fn with(port: u16, ports: Vec<ContainerPort>) -> Instance {
    Instance {
        port,
        ports,
        ..Instance::default()
    }
}

/// The page's name; `main` is the main port.
fn page(i: &Instance, main_http: bool) -> Option<&str> {
    i.page(main_http).map(|p| match p {
        Page::Main => "main",
        Page::Port(p) => p.name.as_str(),
    })
}

#[test]
fn the_page_is_the_port_named_web_then_the_main_one_then_the_first_that_speaks_http() {
    let queue = with(5672, vec![at("metrics", 15692), at("web", 15672)]);
    assert_eq!(page(&queue, false), Some("web"));
    assert_eq!(page(&queue, true), Some("web"));
    let other = with(9000, vec![at("console", 9001)]);
    assert_eq!(page(&other, true), Some("main"));
    assert_eq!(page(&other, false), Some("console"));
    assert_eq!(page(&with(5432, Vec::new()), false), None);
    // `http://<name>` is port 80, whatever else is there.
    assert_eq!(page(&with(80, vec![at("web", 8080)]), true), Some("main"));
    let plain = with(9000, vec![at("web", 8080), at("site", 80)]);
    assert_eq!(page(&plain, true), Some("site"));
}

#[test]
fn a_port_speaks_http_unless_it_carries_udp_or_its_url_says_otherwise() {
    let web = at("web", 8080);
    assert!(web.speaks_http());
    assert_eq!(web.url_at("127.0.0.1:8080"), "http://127.0.0.1:8080");
    let amqp = ContainerPort {
        url: "amqp://$HOST:$PORT".into(),
        ..at("web", 5671)
    };
    assert!(!amqp.speaks_http());
    assert_eq!(amqp.url_at("q.shop.doze:5671"), "amqp://q.shop.doze:5671");
    let udp = ContainerPort {
        protocol: Transport::Both,
        ..at("web", 53)
    };
    assert!(!udp.speaks_http());
    assert_eq!(udp.url_at("127.0.0.1:53"), "");
    assert_eq!(page(&with(1, vec![amqp, udp]), false), None);
}

#[test]
fn ports_that_cannot_be_beside_each_other() {
    let main = Main {
        inside: 5672,
        port: 5672,
    };
    let host = |name: &str, inside, port| ContainerPort {
        port,
        host_port: true,
        ..at(name, inside)
    };
    let said = |ports: &[ContainerPort]| check(main, ports).unwrap_err();
    assert_eq!(check(main, &[at("web", 15672), at("tls", 5671)]), Ok(()));
    assert!(said(&[at("main", 1)]).contains("not \"main\""));
    assert!(said(&[at("Web", 1)]).contains("a–z"));
    assert!(said(&[at("web", 1), at("web", 2)]).contains("declared twice"));
    assert_eq!(
        said(&[at("web", 5672)]),
        "port \"web\" is 5672, and so is the container's own `port`"
    );
    assert_eq!(
        said(&[at("a", 1), at("b", 1)]),
        "port \"b\" is 1, and so is port \"a\""
    );
    assert_eq!(
        said(&[host("a", 1, 5672)]),
        "port \"a\" is reached at 5672, and so is the container's own `port`"
    );
    // What came over a socket is held to it too.
    let moved = ContainerPort {
        port: 9,
        ..at("a", 1)
    };
    assert!(said(&[moved]).contains("no host_port"));
    assert!(said(&[at("a", 0)]).contains("is no port"));
    let none = Main { inside: 0, port: 0 };
    assert!(check(none, &[at("a", 1)]).is_err());
}

#[test]
fn at_80_and_443_doze_answers_for_the_name() {
    let main = |port| Main { inside: port, port };
    let ok = |main_port, p: &ContainerPort| wrong(p, main(main_port), &[], true).is_none();
    assert!(ok(8000, &at("web", 80)), "it is the page then");
    assert!(!ok(443, &at("web", 80)));
    assert!(!ok(80, &at("tls", 443)));
    assert!(!ok(8000, &at("tls", 443)));
    let named = |p: &ContainerPort| wrong(p, main(80), &[], false).is_none();
    assert!(named(&at("tls", 443)), "without names nobody is there");
}
