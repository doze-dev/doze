use super::Peek;
use serde_json::json;

/// A registry file with these entries, each held by this (live) process unless it says otherwise.
fn file(entries: &[(&str, serde_json::Value)]) -> Peek {
    let pid = std::process::id();
    let mut m = serde_json::Map::new();
    for (k, v) in entries {
        let mut v = v.clone();
        if v.get("pid").is_none() {
            v["pid"] = json!(pid);
        }
        m.insert((*k).to_owned(), v);
    }
    Peek::parse(&serde_json::to_vec(&m).unwrap())
}

fn front_80() -> (&'static str, serde_json::Value) {
    ("_ingress", json!({"owner": "doze", "target": "0.0.0.0:80"}))
}

fn route(target: &str) -> serde_json::Value {
    json!({"ip": "127.0.0.4", "owner": "doze", "tier": "instance", "target": target})
}

/// The URL rule, every case: a route and who holds the front door decide it, nothing else.
#[test]
fn the_url_of_a_routed_name_follows_the_front_door() {
    let host = "api.shop.doze";
    let cases: [(Option<&str>, Option<&str>); 3] = [
        (None, Some("http://api.shop.doze:8080")),
        (Some("0.0.0.0:80"), Some("http://api.shop.doze")),
        (Some("127.0.0.1:18080"), Some("http://api.shop.doze:18080")),
    ];
    for (front, want) in cases {
        let mut e = vec![(host, route("127.0.0.4:8080"))];
        if let Some(t) = front {
            e.push(("_ingress", json!({"owner": "doze", "target": t})));
        }
        let p = file(&e);
        assert_eq!(p.url_for(host).as_deref(), want, "front {front:?}");
        // Asked twice, the same: reading never changes what is read.
        assert_eq!(p.url_for(host).as_deref(), want);
    }
}

/// The network daemon's own front door makes a name port-less where it has an address of its own, and nowhere else; a
/// program's front door still says where it was moved to.
#[test]
fn the_daemons_front_door_is_for_names_with_an_address_of_their_own() {
    let host = "web.containers.doze";
    let netd = (
        "_ingress_netd",
        json!({"owner": "doze-netd", "target": "198.19.0.1:50080"}),
    );
    let at = |ip: &str| {
        let mut e = route("127.0.0.1:8080");
        e["ip"] = json!(ip);
        (host, e)
    };
    let own = crate::Net::native().at(0x0902).to_string();
    let p = file(&[at(&own), netd.clone()]);
    assert_eq!(p.front_door_port(), Some("80"));
    assert!(p.netd_fronts() && p.ingress_holder().is_none());
    assert_eq!(
        p.url_for(host).as_deref(),
        Some("http://web.containers.doze")
    );
    let shared = file(&[at("10.1.2.3"), netd.clone()]);
    assert_eq!(
        shared.url_for(host).as_deref(),
        Some("http://web.containers.doze:8080"),
        "claimed before the daemon ran"
    );
    let moved = json!({"owner": "doze", "target": "127.0.0.1:18080"});
    let both = file(&[at(&own), netd, ("_ingress", moved)]);
    assert_eq!(both.front_door_port(), Some("18080"));
}

#[test]
fn a_name_without_a_route_has_no_url() {
    let p = file(&[("db.shop.doze", route(""))]);
    assert_eq!(p.url_for("db.shop.doze"), None);
    assert_eq!(p.url_for("nobody.shop.doze"), None);
}

#[test]
fn the_walk_stops_at_the_zone_and_at_an_exact_name() {
    let p = file(&[
        ("doze", route("127.0.0.9:1")),
        ("containers.doze", {
            let mut e = route("127.0.0.5:80");
            e["exact"] = json!(true);
            e
        }),
        ("aws.harbour.doze", route("127.0.0.4:4566")),
    ]);
    assert_eq!(
        p.url_for("x.doze"),
        None,
        "the zone's root answers for nothing"
    );
    assert_eq!(
        p.url_for("old.containers.doze"),
        None,
        "an exact name is not walked up to"
    );
    assert_eq!(
        p.url_for("containers.doze").as_deref(),
        Some("http://containers.doze:80")
    );
    assert_eq!(
        p.url_for("sqs.aws.harbour.doze").as_deref(),
        Some("http://sqs.aws.harbour.doze:4566"),
        "a name owns its subtree"
    );
}

#[test]
fn a_wildcard_domain_answers_the_names_under_it() {
    let mut d = route("127.0.0.4:8080");
    d["tier"] = json!("domain");
    let p = file(&[("*.dev.acme.com", d), front_80()]);
    assert_eq!(
        p.url_for("api.dev.acme.com").as_deref(),
        Some("http://api.dev.acme.com")
    );
    assert_eq!(p.url_for("acme.com"), None);
}

#[test]
fn dead_parked_and_newer_files_say_nothing() {
    let dead = json!({"pid": 0, "target": "127.0.0.4:80", "owner": "doze"});
    let p = file(&[
        ("api.shop.doze", route("127.0.0.4:8080")),
        ("_ingress", dead),
    ]);
    assert_eq!(p.front_door_port(), None, "a dead holder holds nothing");
    let mut parked = route("127.0.0.4:8080");
    (parked["pid"], parked["parked"]) = (json!(0), json!(super::now_secs()));
    assert_eq!(
        file(&[("api.shop.doze", parked)]).url_for("api.shop.doze"),
        None
    );
    let newer = file(&[
        ("_format", json!({"format": 99})),
        ("api.shop.doze", route("127.0.0.4:8080")),
    ]);
    assert_eq!(
        newer.url_for("api.shop.doze"),
        None,
        "a newer format is not guessed at"
    );
    assert_eq!(Peek::parse(b"not json"), Peek::default());
}

#[test]
fn a_stopped_stacks_url_is_the_one_it_will_have() {
    assert_eq!(
        file(&[]).url_at("API.shop.doze", "8080"),
        "http://api.shop.doze:8080"
    );
    assert_eq!(
        file(&[front_80()]).url_at("api.shop.doze", "8080"),
        "http://api.shop.doze"
    );
    let moved = file(&[(
        "_ingress",
        json!({"owner": "doze", "target": "127.0.0.1:18080"}),
    )]);
    assert_eq!(moved.front_door_port(), Some("18080"));
    assert_eq!(
        moved.url_at("api.shop.doze", "8080"),
        "http://api.shop.doze:18080"
    );
}

#[test]
fn peeking_writes_nothing() {
    let dir = crate::registry::tests::home();
    let path = dir.join(crate::registry::FILE_NAME);
    let raw = r#"{"api.shop.doze":{"pid":0,"target":"127.0.0.4:8080"}}"#;
    std::fs::write(&path, raw).unwrap();
    let p = super::peek(&dir);
    assert_eq!(p.url_for("api.shop.doze"), None);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        raw,
        "the dead entry is left for a writer to prune"
    );
}

/// A name given 127.0.0.1 before this machine had addresses to give has a port of its own there and no more, whatever
/// the network daemon answers for the others; a program's front door is at every address, so it answers that name too.
#[test]
fn a_name_at_localhost_is_told_from_one_with_its_own_address() {
    let mac = crate::Net {
        virtual_: true,
        ..crate::Net::native()
    };
    let own = mac.at(crate::pool::DYNAMIC_BASE).to_string();
    let held = |front: Option<(&'static str, serde_json::Value)>| {
        let mut all = vec![
            ("old.containers.doze", json!({"ip": "127.0.0.1"})),
            ("new.containers.doze", json!({"ip": own})),
        ];
        all.extend(front);
        file(&all)
    };
    let netd = ("_ingress_netd", json!({"target": "198.19.0.1:61000"}));
    for (what, names, want) in [
        ("nobody", held(None), true),
        ("the network daemon", held(Some(netd)), true),
        ("a program", held(Some(front_80())), false),
    ] {
        assert_eq!(
            names.at_localhost(mac, "old.containers.doze"),
            want,
            "{what}"
        );
        assert!(!names.at_localhost(mac, "new.containers.doze"), "{what}");
        assert!(!names.at_localhost(mac, "none.containers.doze"), "{what}");
        let elsewhere = crate::Net {
            virtual_: false,
            ..mac
        };
        assert!(
            !names.at_localhost(elsewhere, "old.containers.doze"),
            "{what}"
        );
    }
}
